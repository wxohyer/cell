//! Actual Host declaration costs. Counts describe the current immutable catalog;
//! no operation name, library name, or catalog cardinality selects a fee path.
use super::*;
use blueprint::{
    ActualCatalogMetrics, CatalogPreparationCost, HostCatalogSource, HostCatalogVisitor,
    HostOperationView, HostValueTypeView,
};

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct InventoryMetrics {
    pub(super) objects: u64,
    pub(super) lists: u64,
    pub(super) elements: u64,
    pub(super) keys: u64,
    pub(super) texts: u64,
    pub(super) string_bytes: u64,
}
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct CatalogCost {
    pub(super) actual: ActualCatalogMetrics,
    pub(super) inventory: InventoryMetrics,
}
fn add(a: u64, b: u64) -> Result<u64, ProjectCommandError> {
    a.checked_add(b)
        .ok_or_else(|| invalid("catalog cost addition overflow"))
}
fn mul(a: u64, b: u64) -> Result<u64, ProjectCommandError> {
    a.checked_mul(b)
        .ok_or_else(|| invalid("catalog cost multiplication overflow"))
}
fn vectors<T>(elements: u64, lists: u64) -> Result<u64, ProjectCommandError> {
    add(mul(elements, 4 * size_of::<T>() as u64)?, mul(lists, 128)?)
}
fn strings(bytes: u64, count: u64) -> Result<u64, ProjectCommandError> {
    add(mul(bytes, 2)?, mul(count, 32)?)
}
fn tree<T>(count: u64) -> Result<u64, ProjectCommandError> {
    let nodes = if count == 0 { 0 } else { 1 + (count - 1) / 5 };
    mul(
        nodes,
        (11 * size_of::<T>() + 12 * size_of::<usize>() + 256) as u64,
    )
}
fn levels(n: u64) -> u64 {
    u64::from(u64::BITS - n.max(1).leading_zeros())
}
fn type_label_bytes(ty: HostValueTypeView<'_>) -> Result<u64, ProjectCommandError> {
    if let Some(id) = ty.type_id() {
        struct Count(u64);
        impl fmt::Write for Count {
            fn write_str(&mut self, text: &str) -> fmt::Result {
                self.0 = self.0.checked_add(text.len() as u64).ok_or(fmt::Error)?;
                Ok(())
            }
        }
        use fmt::Write;
        let mut count = Count(0);
        write!(&mut count, "Nominal({id})").map_err(|_| invalid("nominal label width overflow"))?;
        return Ok(count.0);
    }
    let HostValueTypeView::Existing(ty) = ty else {
        unreachable!("declared nominal type")
    };
    Ok(behavior::data_type_name(
        crate::program_compiler::author_type(ty).map_err(|error| invalid(error.to_string()))?,
    )
    .len() as u64)
}
fn object_kind_label(kind: blueprint::ObjectKind) -> &'static str {
    use blueprint::ObjectKind::*;
    match kind {
        UiInstance => "ui_instance",
        UiWidget => "ui_widget",
        SceneInstance => "scene_instance",
        PrefabInstance => "prefab_instance",
        Entity => "entity",
        Component => "component",
        Animator => "animator",
        AudioSource => "audio_source",
    }
}
/// The callback is the existing opening budget. Both declaration and inventory
/// metadata visits are paid before inspecting fields; only numeric data survives.
pub(super) fn build(
    source: &dyn HostCatalogSource,
    mut reserve: impl FnMut(CatalogPreparationCost) -> Result<(), ProjectCommandError>,
) -> Result<CatalogCost, ProjectCommandError> {
    reserve(CatalogPreparationCost {
        work_units: 1,
        staged_bytes: 0,
    })?;
    let entire_build_identity = source.identity();
    let actual =
        blueprint::try_measure_host_catalog(source, &mut reserve).map_err(|error| match error {
            blueprint::CatalogBuildError::Reservation(error) => error,
            blueprint::CatalogBuildError::Source(error) => invalid(error),
        })?;
    struct Inventory<'a, F> {
        shape: InventoryMetrics,
        reserve: &'a mut F,
        error: Option<ProjectCommandError>,
        armed: bool,
    }
    impl<F: FnMut(CatalogPreparationCost) -> Result<(), ProjectCommandError>> Inventory<'_, F> {
        fn pay(&mut self, work_units: u64) -> Result<(), String> {
            if let Some(error) = self.error.as_ref() {
                return Err(error.to_string());
            }
            (self.reserve)(CatalogPreparationCost {
                work_units,
                staged_bytes: 0,
            })
            .map_err(|error| {
                let message = error.to_string();
                self.error = Some(error);
                message
            })
        }
        fn append(&mut self, spec: HostOperationView<'_>) -> Result<(), ProjectCommandError> {
            self.shape.objects = add(self.shape.objects, 1)?;
            self.shape.lists = add(self.shape.lists, 2)?;
            self.shape.elements = add(self.shape.elements, 1)?;
            self.shape.keys = add(self.shape.keys, 5)?;
            self.shape.texts = add(self.shape.texts, 2)?;
            let kind = match spec.kind {
                HostOperationKind::Query => "query",
                HostOperationKind::Command => "command",
                HostOperationKind::Task => "task",
            };
            for text in [
                "blueprint.host_operation",
                "blueprint.host_version",
                "blueprint.host_kind",
                "blueprint.inputs",
                "blueprint.outputs",
                spec.operation.identifier(),
                kind,
            ] {
                self.shape.string_bytes = add(self.shape.string_bytes, text.len() as u64)?;
            }
            for ports in [spec.inputs, spec.outputs] {
                for index in 0..ports.len() {
                    self.pay(1).map_err(invalid)?;
                    let port = ports.get(index).expect("catalog port index");
                    // TypeId Display visits a bounded complete typed identity;
                    // reserve formatting work before invoking its formatter.
                    self.pay(128).map_err(invalid)?;
                    self.shape.objects = add(self.shape.objects, 1)?;
                    self.shape.elements = add(self.shape.elements, 1)?;
                    self.shape.keys = add(self.shape.keys, 2)?;
                    self.shape.texts = add(self.shape.texts, 2)?;
                    self.shape.string_bytes = sum(&[
                        self.shape.string_bytes,
                        "behavior.name".len() as u64,
                        "behavior.type".len() as u64,
                        port.name.len() as u64,
                        type_label_bytes(port.ty)?,
                    ])?;
                    if let Some(kind) = port.object_kind {
                        self.shape.keys = add(self.shape.keys, 1)?;
                        self.shape.texts = add(self.shape.texts, 1)?;
                        self.shape.string_bytes = sum(&[
                            self.shape.string_bytes,
                            "blueprint.object_kind".len() as u64,
                            object_kind_label(kind).len() as u64,
                        ])?;
                    }
                }
            }
            Ok(())
        }
    }
    impl<F: FnMut(CatalogPreparationCost) -> Result<(), ProjectCommandError>> HostCatalogVisitor
        for Inventory<'_, F>
    {
        fn before_operation(&mut self) -> Result<(), String> {
            if self.armed {
                return Err("catalog duplicate preflight".into());
            }
            self.pay(1)?;
            self.armed = true;
            Ok(())
        }
        fn operation(&mut self, spec: HostOperationView<'_>) -> Result<(), String> {
            if !std::mem::replace(&mut self.armed, false) {
                return Err("catalog operation not prepaid".into());
            }
            self.append(spec).map_err(|error| {
                let message = error.to_string();
                if self.error.is_none() {
                    self.error = Some(error);
                }
                message
            })
        }
    }
    reserve(CatalogPreparationCost {
        work_units: 1,
        staged_bytes: 0,
    })?;
    let before = source.identity();
    reserve(CatalogPreparationCost {
        work_units: add(
            entire_build_identity.namespace.len() as u64,
            before.namespace.len() as u64,
        )?,
        staged_bytes: 0,
    })?;
    if before != entire_build_identity {
        return Err(invalid(
            "catalog identity changed between declaration and inventory measurement",
        ));
    }
    let mut visitor = Inventory {
        shape: InventoryMetrics {
            lists: 1,
            ..Default::default()
        },
        reserve: &mut reserve,
        error: None,
        armed: false,
    };
    let result = source.visit(&mut visitor);
    if let Some(error) = visitor.error {
        return Err(error);
    }
    result.map_err(invalid)?;
    if visitor.armed {
        return Err(invalid("catalog dangling preflight"));
    }
    let inventory = visitor.shape;
    reserve(CatalogPreparationCost {
        work_units: 1,
        staged_bytes: 0,
    })?;
    let after = source.identity();
    reserve(CatalogPreparationCost {
        work_units: add(before.namespace.len() as u64, after.namespace.len() as u64)?,
        staged_bytes: 0,
    })?;
    if before != after || after != entire_build_identity {
        return Err(invalid(
            "catalog identity changed during inventory measurement",
        ));
    }
    Ok(CatalogCost { actual, inventory })
}
impl CatalogCost {
    pub(super) fn inventory_native(self) -> Result<u64, ProjectCommandError> {
        // Every inventory object has 2..=5 fields: one BTree leaf per object.
        sum(&[
            size_of::<SemanticValue>() as u64 + 32,
            mul(
                self.inventory.objects,
                (11 * (size_of::<cell_semantics::SemanticName>() + size_of::<SemanticValue>())
                    + 12 * size_of::<usize>()
                    + 256) as u64,
            )?,
            vectors::<SemanticValue>(self.inventory.elements, self.inventory.lists)?,
            strings(
                self.inventory.string_bytes,
                add(self.inventory.keys, self.inventory.texts)?,
            )?,
        ])
    }
    pub(super) fn spec_native(self) -> Result<u64, ProjectCommandError> {
        sum(&[
            vectors::<blueprint::HostOperationSpec>(self.actual.operations, 1)?,
            vectors::<blueprint::HostParameter>(self.actual.ports, self.actual.port_lists)?,
            strings(self.actual.port_name_bytes, self.actual.ports)?,
        ])
    }
    pub(super) fn signatures_native(self) -> Result<u64, ProjectCommandError> {
        sum(&[
            vectors::<blueprint_definition::HostSignature>(self.actual.operations, 1)?,
            vectors::<PinDefinition>(self.actual.ports, self.actual.port_lists)?,
            strings(
                mul(self.actual.port_name_bytes, 2)?,
                mul(self.actual.ports, 2)?,
            )?,
        ])
    }
    fn catalog_scratch(self) -> Result<u64, ProjectCommandError> {
        add(
            tree::<blueprint::HostOperation>(self.actual.operations)?,
            mul(mul(self.actual.ports, 2)?, tree::<&str>(1)?)?,
        )
    }
    fn validation_scratch(self) -> Result<u64, ProjectCommandError> {
        add(
            tree::<blueprint::HostOperation>(self.actual.operations)?,
            mul(2, self.catalog_scratch()?)?,
        )
    }
    pub(super) fn retained(self) -> Result<u64, ProjectCommandError> {
        // This lease owns catalog specs and reaches all source backing, even
        // when construction only cloned a pre-existing Arc.
        sum(&[
            self.spec_native()?,
            self.actual.retained_source_bytes,
            size_of::<Self>() as u64 + 64,
        ])
    }
    /// Cold compiler conversion: borrowed prepared specs, one available-spec
    /// clone, one output signature Vec and the real validator/used-op sets.
    pub(super) fn signature_conversion_upper(
        self,
        conversions: u64,
        nodes_upper: u64,
    ) -> Result<cell_project::ProjectDomainTypedActionUpperBound, ProjectCommandError> {
        let signature = self.signatures_native()?;
        let used = tree::<blueprint_definition::HostOperation>(nodes_upper)?;
        let scratch = sum(&[self.validation_scratch()?, used])?;
        let owning = sum(&[self.spec_native()?, signature, scratch])?;
        let used_work = mul(
            nodes_upper,
            sum(&[
                size_of::<NodeData>() as u64,
                mul(
                    levels(nodes_upper),
                    size_of::<blueprint_definition::HostOperation>() as u64,
                )?,
            ])?,
        )?;
        let names = mul(
            mul(self.actual.ports, 4)?,
            mul(
                levels(self.actual.max_ports_per_list),
                self.actual.max_port_name_bytes,
            )?,
        )?;
        Ok(cell_project::ProjectDomainTypedActionUpperBound {
            work_units: mul(conversions, sum(&[owning, used_work, names])?)?,
            staged_bytes: owning,
            resident_bytes: signature,
        })
    }
    pub(super) fn full_property(
        self,
        passes: u64,
    ) -> Result<cell_project::ProjectDomainTypedActionUpperBound, ProjectCommandError> {
        let inventory = self.inventory_native()?;
        let spec = self.spec_native()?;
        let signatures = self.signatures_native()?;
        let scratch = self.validation_scratch()?;
        // Current control-flow multiplicities, independent of declaration names
        // or catalog width. Every owning copy and comparison is represented.
        let conversions = mul(14, passes)?;
        let conversion = sum(&[mul(2, spec)?, signatures, scratch])?;
        let catalog = add(spec, self.catalog_scratch()?)?;
        let comparisons = mul(
            mul(mul(2, self.actual.ports)?, 2)?,
            mul(
                levels(self.actual.max_ports_per_list),
                self.actual.max_port_name_bytes,
            )?,
        )?;
        Ok(cell_project::ProjectDomainTypedActionUpperBound {
            work_units: sum(&[
                mul(passes, spec)?,
                mul(mul(12, passes)?, inventory)?,
                mul(conversions, conversion)?,
                mul(mul(6, passes)?, catalog)?,
                mul(add(mul(2, conversions)?, mul(6, passes)?)?, comparisons)?,
            ])?,
            staged_bytes: sum(&[mul(4, inventory)?, mul(3, spec)?, signatures, scratch])?,
            resident_bytes: 0,
        })
    }
    /// Deterministic ceiling for the exact per-operation materializer. This
    /// includes cumulative outer-Vec reallocations, rather than treating the
    /// final Vec's retained capacity as total construction work/staging.
    pub(super) fn constructor_upper(
        self,
    ) -> Result<cell_project::ProjectDomainWorkingStateOpenUpperBound, ProjectCommandError> {
        let operations = self.actual.operations;
        let prefixes = mul(operations, add(operations, 1)?)? / 2;
        let moves = mul(prefixes, size_of::<blueprint::HostOperationSpec>() as u64)?;
        let owned = self.actual.owned_specs_upper_bound().map_err(invalid)?;
        let metadata = self.actual.metadata_work().map_err(invalid)?;
        Ok(cell_project::ProjectDomainWorkingStateOpenUpperBound {
            work_units: sum(&[self.actual.constructor_work, moves, metadata])?,
            staged_bytes: sum(&[owned, moves, mul(operations, 256)?])?,
            resident_bytes: self.retained()?,
        })
    }
    pub(super) fn cold_upper(
        self,
    ) -> Result<cell_project::ProjectDomainWorkingStateOpenUpperBound, ProjectCommandError> {
        let full = self.full_property(1)?;
        let constructor = self.constructor_upper()?;
        Ok(cell_project::ProjectDomainWorkingStateOpenUpperBound {
            work_units: add(full.work_units, constructor.work_units)?,
            staged_bytes: add(full.staged_bytes, constructor.staged_bytes)?,
            resident_bytes: self.retained()?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn catalog(name: &str, ports: usize) -> Vec<blueprint::HostOperationSpec> {
        vec![blueprint::HostOperationSpec {
            operation: blueprint::HostOperation::RuntimeLog,
            version: 1,
            kind: HostOperationKind::Command,
            inputs: (0..ports)
                .map(|index| blueprint::HostParameter {
                    name: format!("{name}{index}"),
                    ty: blueprint::ValueType::Float,
                    object_kind: None,
                })
                .collect(),
            outputs: vec![],
        }]
    }
    fn measure(specs: &[blueprint::HostOperationSpec]) -> CatalogCost {
        build(
            &blueprint::HostCatalogView {
                identity: blueprint::HostCatalogIdentity {
                    namespace: "test.unlisted.catalog",
                    generation: 1,
                    schema: 1,
                    rules: 1,
                },
                specs,
            },
            |_| Ok(()),
        )
        .unwrap()
    }
    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn unknown_catalog_shape_controls_all_bounds() {
        let small = catalog("p", 1);
        let large = catalog("an_unlisted_long_parameter_name", 7);
        let a = measure(&small);
        let b = measure(&large);
        assert_eq!(a.actual.operations, b.actual.operations);
        assert!(b.actual.ports > a.actual.ports);
        assert!(b.inventory.string_bytes > a.inventory.string_bytes);
        assert!(b.inventory_native().unwrap() > a.inventory_native().unwrap());
        assert!(b.full_property(2).unwrap().work_units > a.full_property(2).unwrap().work_units);
        let (inventory, peak, _) =
            super::super::super::wire_patch::tests::noalloc_wire_hooks::measured_peak_bytes(|| {
                behavior::host_operation_inventory(&large).unwrap()
            });
        assert_eq!(inventory.len(), 1);
        assert!(
            peak as u64 <= b.inventory_native().unwrap(),
            "peak={peak} bound={b:?}"
        );
        let constructor = b.constructor_upper().unwrap();
        assert!(constructor.staged_bytes >= b.actual.owned_specs_upper_bound().unwrap());
        assert!(constructor.resident_bytes >= b.retained().unwrap());
    }
    #[test]
    fn original_project_budget_error_is_preserved() {
        let specs = catalog("p", 1);
        let expected = ProjectCommandError::new(
            ProjectErrorCode::BudgetExceeded,
            "test original budget identity",
        );
        let error = build(
            &blueprint::HostCatalogView {
                identity: blueprint::HostCatalogIdentity {
                    namespace: "test.denied",
                    generation: 1,
                    schema: 1,
                    rules: 1,
                },
                specs: &specs,
            },
            |_| Err(expected.clone()),
        )
        .unwrap_err();
        assert_eq!(error, expected);
    }
}
impl CatalogCost {
    /// One host_operation_inventory call on the actual immutable catalog.
    /// The returned shape describes the SemanticValue::List serialization
    /// before the enclosing owner adds its own property, action, or envelope.
    pub(in crate::program_adapter::incremental) fn query_inventory_metrics(
        self,
    ) -> Result<
        (
            cell_project::ProjectDomainTypedActionUpperBound,
            BlueprintDefinitionWitnessShape,
        ),
        ProjectCommandError,
    > {
        let i = self.inventory;
        let integers = self.actual.operations;
        let tags = sum(&[i.objects, i.lists, i.texts, integers])?;
        let objects = add(tags, i.objects)?;
        let fields = add(mul(2, tags)?, i.keys)?;
        let strings = sum(&[mul(3, tags)?, i.keys, i.texts])?;
        let encoded = sum(&[
            mul(6, i.string_bytes)?,
            mul(tags, 16)?,
            mul(strings, 2)?,
            mul(integers, 20)?,
            mul(objects, 2)?,
            mul(i.lists, 2)?,
            mul(fields, 2)?,
            i.elements,
        ])?;
        let source = BlueprintDefinitionWitnessShape {
            records: 1,
            compact_bytes: encoded,
            objects,
            fields,
            arrays: i.lists,
            items: i.elements,
            strings,
        };
        let owned = self.inventory_native()?;
        let validation = self.validation_scratch()?;
        // BTreeMap::from first collects each tiny descriptor field array.
        // Port labels can be formatted before being moved into their row.
        let fields_native = mul(
            i.keys,
            (size_of::<(cell_semantics::SemanticName, SemanticValue)>() + 32) as u64,
        )?;
        let stage = sum(&[owned, validation, fields_native, mul(i.string_bytes, 2)?])?;
        let compare = mul(
            mul(
                self.actual.port_name_bytes,
                levels(self.actual.max_ports_per_list) + 1,
            )?,
            2,
        )?;
        Ok((
            cell_project::ProjectDomainTypedActionUpperBound {
                work_units: sum(&[
                    stage,
                    compare,
                    self.actual.metadata_work().map_err(invalid)?,
                    i.string_bytes,
                ])?,
                staged_bytes: stage,
                resident_bytes: owned,
            },
            source,
        ))
    }
}
