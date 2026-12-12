//! 原Plot样本只作普通真实库回归，不参与生产费用选择。
use super::*;
fn build(
    definition: &BlueprintDefinition,
    specs: &[blueprint::HostOperationSpec],
) -> Result<type_resolution_cost::TypeResolutionMetrics, ProjectCommandError> {
    type_resolution_cost::build(
        definition,
        specs,
        record_metric_work(native(definition, true)?)?,
        |_| Ok(()),
    )
}
// This is the real code-owned SDK contract; only tests compile its constructors.
// Production has no dependency on player or any application composition root.
#[cfg(test)]
#[path = "../../../../../player/src/functions/builtin/plot_types.rs"]
mod stock_plot;
#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    fn fixture() -> (AssetId, BlueprintProgramDocument) {
        let mut ids = SequenceIdGenerator::new(928_000_000);
        let asset = ids.generate();
        let mut document = decode_program(&crate::program_adapter::empty(asset).unwrap()).unwrap();
        document
            .attachment
            .inline_definition_mut()
            .unwrap()
            .library_imports
            .push(blueprint_definition::LibraryImport {
                reference_owner: None,
                id: ids.generate(),
                library: stock_plot::registered().spec().clone(),
                callables: stock_plot::registered()
                    .spec()
                    .functions
                    .iter()
                    .map(|function| stock_plot::registered().exact_ref(&function.id).unwrap())
                    .collect(),
                package_source: None,
            });
        (asset, document)
    }
    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn real_plot_raw_predecode_bounds_dominate_borrowed_projection_and_digest() {
        let (_, document) = fixture();
        let definition = document.attachment.inline_definition().unwrap();
        let library = &definition.library_imports[0].library;
        assert_eq!(library.types.len(), 3);
        assert_eq!(library.functions.len(), 5);
        assert_eq!(
            cell_blueprint_function::library_type_contract_digest(library).unwrap(),
            blueprint::plot_protocol::TYPE_DIGEST
        );
        // The owning catalog has a separate cold allocation probe. Measure
        // only the visitors borrowing that catalog and the author records.
        let specs = blueprint::builtin_operation_specs();
        let ((typed, shape), visitor_peak, _) =
            super::super::super::wire_patch::tests::noalloc_wire_hooks::measured_peak_bytes(|| {
                (
                    build(definition, &specs).unwrap(),
                    json_owning::measure(library).unwrap(),
                )
            });
        assert!(
            visitor_peak <= 72,
            "cold visitors may format one bounded integer scalar, never construct author data: peak={visitor_peak}"
        );
        let bytes = serde_json::to_vec(&document).unwrap();
        let raw = type_resolution_raw::inspect(&bytes, |_| Ok(())).unwrap();
        assert!(
            raw.work >= typed.work && raw.stage >= typed.stage,
            "raw={raw:?} typed={typed:?}"
        );
        let (digest, peak, allocated) =
            super::super::super::wire_patch::tests::noalloc_wire_hooks::measured_peak_bytes(|| {
                cell_blueprint_function::library_type_contract_digest(library).unwrap()
            });
        assert_eq!(digest, blueprint::plot_protocol::TYPE_DIGEST);
        assert!(
            peak as u64 <= typed.stage,
            "peak={peak} fee={typed:?} shape={shape:?}"
        );
        assert!(
            allocated as u64 <= typed.work,
            "allocated={allocated} fee={typed:?}"
        );
        println!(
            "PLOT_NOMINAL types={} functions={} value_shape={shape:?} raw={raw:?} typed={typed:?} peak={peak} allocated={allocated}",
            library.types.len(),
            library.functions.len()
        );
    }
    #[test]
    fn raw_predecode_covers_existing_struct_sequence_spellings() {
        let (_, document) = fixture();
        let typed = build(
            document.attachment.inline_definition().unwrap(),
            &blueprint::builtin_operation_specs(),
        )
        .unwrap();
        let original = serde_json::to_value(&document).unwrap();
        let mut variants = Vec::new();
        let definition = &original["attachment"]["source"]["definition"];
        let ordered = [
            "types",
            "id",
            "graphs",
            "main_event_graph",
            "variables",
            "events",
            "interfaces",
            "handlers",
            "bindings",
            "imports",
            "library_imports",
        ]
        .into_iter()
        .map(|field| {
            definition
                .get(field)
                .cloned()
                .unwrap_or_else(|| serde_json::json!([]))
        })
        .collect::<Vec<_>>();
        let mut definition_sequence = original.clone();
        definition_sequence["attachment"]["source"]["definition"] = serde_json::json!(ordered);
        variants.push(definition_sequence);
        let mut source_sequence = original.clone();
        source_sequence["attachment"]["source"] = serde_json::json!(["inline", definition]);
        variants.push(source_sequence);
        let mut attachment_sequence = original.clone();
        attachment_sequence["attachment"] = serde_json::json!([
            original["attachment"]["slot_id"],
            original["attachment"]["source"],
            original["attachment"]["slot"]
        ]);
        variants.push(attachment_sequence);
        variants.push(serde_json::json!([
            original["schema_id"],
            original["schema_version"],
            original["attachment"],
            original["main_graph"]
        ]));
        for value in variants {
            let bytes = serde_json::to_vec(&value).unwrap();
            let decoded =
                decode_program(&bytes).expect("existing owning serde accepts this sequence");
            assert_eq!(
                decoded
                    .attachment
                    .inline_definition()
                    .unwrap()
                    .library_imports
                    .len(),
                1
            );
            let raw = type_resolution_raw::inspect(&bytes, |_| Ok(())).unwrap();
            assert!(
                raw.work >= typed.work && raw.stage >= typed.stage,
                "raw={raw:?} typed={typed:?}"
            );
        }
    }
    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn real_plot_full_property_and_inverse_fit_original_caps() {
        let (asset, mut doc) = fixture();
        let graph = doc.main_graph;
        let definition = doc.attachment.inline_definition_mut().unwrap();
        let mut ids = SequenceIdGenerator::new(929_000_000);
        let node = NodeData::new(ids.generate(), NodeTemplate::FormatText);
        let target = node_semantic_ref(
            asset.into_raw(),
            GraphTarget::Definition {
                definition: definition.id,
                graph,
            },
            node.id,
        );
        definition
            .graphs
            .iter_mut()
            .find(|g| g.id == graph)
            .unwrap()
            .data
            .push_node(node, [240., 0.]);
        let bytes = encode_program(&doc).unwrap();
        let body = open_program(asset, &bytes).unwrap().unwrap();
        let source = body.as_any().unwrap().downcast_ref::<Working>().unwrap();
        let request = SemanticActionRequest {
            request_id: ids.generate(),
            target,
            operation: name("blueprint.property_set"),
            arguments: BTreeMap::from([
                (
                    name("blueprint.property_name"),
                    SemanticValue::Text("blueprint.arguments".into()),
                ),
                (name("blueprint.property_value"), SemanticValue::Number(2.)),
            ]),
            expected_revision: Some(0),
            dry_run: false,
        };
        let context = cell_project::ProjectDomainPrepareContext::new(
            ids.generate(),
            asset,
            ids.generate(),
            cell_project::ProjectEditCursor {
                session: ids.generate(),
                seq: 0,
            },
        );
        let upper = prepare_upper(source, &request, json_len(&request) as u64).unwrap();
        assert!(
            upper.work_units <= 256 << 20
                && upper.staged_bytes <= 64 << 20
                && upper.resident_bytes <= 64 << 20,
            "{upper:?}"
        );
        let (result, peak, allocated) =
            super::super::super::wire_patch::tests::noalloc_wire_hooks::measured_peak_bytes(|| {
                body.prepare_action_with_context(asset, 0, &request, Some(&context))
                    .unwrap()
                    .unwrap()
            });
        assert!(
            peak as u64 <= upper.staged_bytes,
            "peak={peak} upper={upper:?}"
        );
        assert!(
            allocated as u64 <= upper.work_units,
            "allocated={allocated} upper={upper:?}"
        );
        let next = body.transition(&result.delta, false).unwrap();
        let reverse = transition_upper(
            next.as_any().unwrap().downcast_ref::<Working>().unwrap(),
            &result.delta,
            json_len(&result.delta) as u64,
            true,
        )
        .unwrap()
        .peak;
        assert!(
            reverse.work_units <= 256 << 20
                && reverse.staged_bytes <= 64 << 20
                && reverse.resident_bytes <= 64 << 20,
            "{reverse:?}"
        );
        assert_eq!(
            next.transition(&result.delta, true).unwrap().encode(),
            bytes
        );
        println!(
            "PLOT_PROPERTY upper={upper:?} reverse={reverse:?} peak={peak} allocated={allocated}"
        );
    }
}
