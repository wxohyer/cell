//! Test-only graph construction. Validation/compilation remain the real SDK and
//! pure compiler; no editor, Project storage, or runtime dispatch is reproduced.
use blueprint_definition::*;
use cell_blueprint_function::LibraryCatalogEntry;
use cell_id::{IdGeneratorExt, NamespacedIdGenerator, SystemIdGenerator};
use std::collections::BTreeMap;

pub(super) fn create_call(
    definition: &mut BlueprintDefinition,
    graph: GraphId,
    entry: LibraryCatalogEntry,
    _position: [f32; 2],
) -> Result<NodeId, String> {
    entry.validate()?;
    let source = LibraryImportSourceKey::for_callable(
        &entry.library,
        entry.package_source,
        &entry.reference.implementation,
    );
    let existing = definition
        .library_imports
        .iter()
        .position(|i| i.source_key().ok().as_ref() == Some(&source));
    let import = if let Some(index) = existing {
        let import = &mut definition.library_imports[index];
        assert_eq!(&import.library, entry.library.as_ref());
        assert_eq!(import.package_source, entry.package_source);
        if !import.callables.contains(&entry.reference) {
            import.callables.push(entry.reference.clone());
        }
        import.id
    } else {
        let id = SystemIdGenerator.generate();
        definition.library_imports.push(LibraryImport {
            reference_owner: None,
            id,
            library: entry.library.as_ref().clone(),
            callables: vec![entry.reference.clone()],
            package_source: entry.package_source,
        });
        id
    };
    let id = SystemIdGenerator.generate();
    let mut node = NodeData::new(id, NodeTemplate::LibraryCall);
    node.property = NodeProperty::LibraryCall(LibraryCallProperty {
        context_target: None,
        import: Some(import),
        function_id: entry.reference.identity.function_id.clone(),
        error_mode: LibraryErrorMode::Propagate,
        input_overrides: BTreeMap::new(),
        parameter_overrides: BTreeMap::new(),
    });
    node.dynamic_pins = node_signature(definition, graph, &node, &[]).map_err(|e| e.to_string())?;
    let pins = NamespacedIdGenerator::new(*id.as_raw());
    node.pins = node
        .dynamic_pins
        .iter()
        .map(|p| pins.derive(format!("pin/{}", p.id)))
        .collect();
    definition
        .graphs
        .iter_mut()
        .find(|g| g.id == graph)
        .ok_or("fixture graph missing")?
        .data
        .nodes
        .push(node);
    Ok(id)
}

/// The executable's test build supplies the same pinned manifest as production.
/// This is explicit fixture composition, never a production environment fallback.
pub(super) fn task_host(
    libraries: std::sync::Arc<crate::functions::PreparedFunctionLibraries>,
) -> super::function_tasks::FunctionTaskHost {
    let mut host = super::function_tasks::FunctionTaskHost::new(libraries);
    #[cfg(all(unix, not(target_arch = "wasm32")))]
    {
        const EXPECTED: Option<&str> = option_env!("CELL_FUNCTION_HELPER_SHA256");
        host.native_helper = Some(std::sync::Arc::new(|| {
            let executable = std::env::current_exe().map_err(|_| {
                blueprint::LibraryCallError::new(
                    blueprint::LibraryCallErrorKind::Unavailable,
                    "cell.library.helper_location",
                    "test executable location unavailable",
                )
            })?;
            crate::platform::helper::plan_at(
                &executable,
                EXPECTED,
                crate::platform::helper::POLICY_VERSION,
            )
        }));
    }
    host
}
