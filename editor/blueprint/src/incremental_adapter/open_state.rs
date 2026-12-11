//! 蓝图增量工作态的打开入口（程序/库/已校验文档）与候选捕获。

use super::*;

#[cfg(test)]
pub(crate) fn open_program(
    asset: AssetId,
    bytes: &[u8],
) -> Result<Option<Arc<dyn ProjectDomainWorkingState>>, ProjectCommandError> {
    // 显式纯候选入口；正式ProjectAdapter只调用下方带已准备env的入口。
    open_program_with_environment(
        asset,
        bytes,
        node_budget::domain_environment::PreparedEnvironment::utility_only()?,
    )
}
pub(crate) fn open_program_with_environment(
    asset: AssetId,
    bytes: &[u8],
    environment: Arc<node_budget::domain_environment::PreparedEnvironment>,
) -> Result<Option<Arc<dyn ProjectDomainWorkingState>>, ProjectCommandError> {
    open_program_source(asset, bytes, environment, None)
}

pub(crate) fn open_program_shared_with_environment(
    asset: AssetId,
    bytes: Arc<Vec<u8>>,
    environment: Arc<node_budget::domain_environment::PreparedEnvironment>,
) -> Result<Option<Arc<dyn ProjectDomainWorkingState>>, ProjectCommandError> {
    // 不把调用方多余的 capacity 变为新的 Base 长期责任。
    if bytes.capacity() != bytes.len() {
        return open_program_with_environment(asset, bytes.as_slice(), environment);
    }
    open_program_source(asset, bytes.as_slice(), environment, Some(bytes.clone()))
}

pub(super) fn open_program_source(
    asset: AssetId,
    bytes: &[u8],
    environment: Arc<node_budget::domain_environment::PreparedEnvironment>,
    original: Option<Arc<Vec<u8>>>,
) -> Result<Option<Arc<dyn ProjectDomainWorkingState>>, ProjectCommandError> {
    count_decode();
    let document = crate::program_document::decode_program_with_host(
        bytes,
        &crate::standalone_host::PreparedProgramHost {
            catalog: environment.catalog(),
            registry: environment.registry(),
        },
    )?;
    open_validated_program(asset, bytes, document, environment, original, false)
}

pub(crate) fn open_validated_program(
    asset: AssetId,
    bytes: &[u8],
    document: BlueprintProgramDocument,
    environment: Arc<node_budget::domain_environment::PreparedEnvironment>,
    original: Option<Arc<Vec<u8>>>,
    paged: bool,
) -> Result<Option<Arc<dyn ProjectDomainWorkingState>>, ProjectCommandError> {
    if document.attachment.inline_definition().is_none() {
        return Ok(None);
    }
    let mut references: Vec<_> = document
        .attachment
        .slot
        .resources
        .values()
        .cloned()
        .collect();
    references.extend(public_interface::definition_referenced_assets(
        document.attachment.inline_definition().unwrap(),
    ));
    open_root_with_shape(
        asset,
        bytes,
        Document::Program(document),
        references,
        PROGRAM_SCHEMA,
        Some(environment),
        original,
        Some(if paged {
            node_budget::OpeningRoot::PagedProgram
        } else {
            node_budget::OpeningRoot::Program
        }),
    )
    .map(|root| Some(root as Arc<dyn ProjectDomainWorkingState>))
}
pub(crate) fn open_library(
    asset: AssetId,
    bytes: &[u8],
    references: Vec<ProjectDomainAssetReference>,
) -> Result<Option<Arc<dyn ProjectDomainWorkingState>>, ProjectCommandError> {
    count_decode();
    let document = library_document::decode_library(bytes)?;
    open(
        asset,
        bytes,
        Document::Library(document),
        references,
        LIBRARY_SCHEMA,
        None,
    )
    .map(Some)
}
pub(super) fn open(
    asset: AssetId,
    bytes: &[u8],
    document: Document,
    references: Vec<ProjectDomainAssetReference>,
    schema: &'static str,
    environment: Option<Arc<node_budget::domain_environment::PreparedEnvironment>>,
) -> Result<Arc<dyn ProjectDomainWorkingState>, ProjectCommandError> {
    open_with_original(
        asset,
        bytes,
        document,
        references,
        schema,
        environment,
        None,
    )
}

pub(super) fn open_with_original(
    asset: AssetId,
    bytes: &[u8],
    document: Document,
    references: Vec<ProjectDomainAssetReference>,
    schema: &'static str,
    environment: Option<Arc<node_budget::domain_environment::PreparedEnvironment>>,
    original: Option<Arc<Vec<u8>>>,
) -> Result<Arc<dyn ProjectDomainWorkingState>, ProjectCommandError> {
    Ok(open_root(
        asset,
        bytes,
        document,
        references,
        schema,
        environment,
        original,
    )?)
}
pub(super) fn open_root(
    asset: AssetId,
    bytes: &[u8],
    document: Document,
    references: Vec<ProjectDomainAssetReference>,
    schema: &'static str,
    environment: Option<Arc<node_budget::domain_environment::PreparedEnvironment>>,
    original: Option<Arc<Vec<u8>>>,
) -> Result<Arc<Working>, ProjectCommandError> {
    let opening_root = match document {
        Document::Program(_) => Some(node_budget::OpeningRoot::Program),
        Document::Definition(_) if environment.is_some() => {
            Some(node_budget::OpeningRoot::Definition)
        }
        _ => None,
    };
    open_root_with_shape(
        asset,
        bytes,
        document,
        references,
        schema,
        environment,
        original,
        opening_root,
    )
}

#[allow(clippy::too_many_arguments)]
fn open_root_with_shape(
    asset: AssetId,
    bytes: &[u8],
    document: Document,
    references: Vec<ProjectDomainAssetReference>,
    schema: &'static str,
    environment: Option<Arc<node_budget::domain_environment::PreparedEnvironment>>,
    original: Option<Arc<Vec<u8>>>,
    opening_root: Option<node_budget::OpeningRoot>,
) -> Result<Arc<Working>, ProjectCommandError> {
    let definition = document.definition();
    let definition_headers = opening_root.is_some_and(node_budget::OpeningRoot::has_headers);
    let indexed = opening_root.is_some();
    let opening = opening_root
        .map(|root| {
            node_budget::opening_analysis_for(
                bytes,
                environment
                    .as_ref()
                    .ok_or_else(|| invalid("indexed definition environment missing"))?,
                root,
                |_| Ok(()),
            )
        })
        .transpose()?;
    let mut locations = BTreeMap::new();
    let mut node_tables = NodeTables::default();
    let mut required_enabled = BTreeSet::new();
    let mut text_bytes = 0;
    for (graph_index, graph) in definition.graphs.iter().enumerate() {
        // This is the exact cold Definition rule: a graph containing its
        // FunctionEntry must retain enabled Entry and Return endpoints. Typed
        // node/declaration effects cannot change graph membership or templates.
        let function_graph = graph
            .data
            .nodes
            .iter()
            .any(|node| node.template == NodeTemplate::FunctionEntry);
        let mut members = NodeMembers::default();
        text_bytes += graph.name.len();
        let target = GraphTarget::Definition {
            definition: definition.id,
            graph: graph.id,
        };
        for (node_index, node) in graph.data.nodes.iter().enumerate() {
            if !indexed {
                locations.insert((graph.id, node.id), (graph_index, node_index));
            }
            text_bytes += node_text(node);
            if function_graph
                && matches!(
                    node.template,
                    NodeTemplate::FunctionEntry | NodeTemplate::Return
                )
            {
                required_enabled.insert(node_semantic_ref(asset.into_raw(), target, node.id));
            }
            let image = NodeImage {
                node: Arc::new(node.clone()),
                presentation: graph.data.presentation.nodes.get(&node.id).cloned(),
            };
            members = members
                .append_new(node.id, Arc::new(image), MemberBudget::UNRESTRICTED)
                .map_err(|_| invalid("cold node identity/order table invalid"))?
                .0;
        }
        node_tables = node_tables.inserted(graph.id, members).0;
    }
    // Pretty-print expansion is measured once at the cold boundary. Subsequent
    // constant-shape field substitutions adjust their exact serialized length.
    count_encode();
    // 借用同一 pretty 编码流精确计长，不为长度复制全文或构造正文 Vec。
    let canonical_len = match &document {
        Document::Program(document) => pretty_record_contribution(document, 0),
        Document::Library(document) => pretty_record_contribution(document, 0),
        Document::Definition(definition) => pretty_record_contribution(
            definition,
            if indexed {
                ATTACHMENT_DEFINITION_INDENT
            } else {
                0
            },
        ),
    };
    if canonical_len > MAX_BODY_BYTES {
        return Err(invalid("typed document exceeds byte budget"));
    }
    let variables = DeclarationMembers::from_values(&document.definition().variables)?;
    let interfaces = DeclarationMembers::from_values(&document.definition().interfaces)?;
    let mut groups = GroupTables::default();
    for graph in &document.definition().graphs {
        let mut entries = PersistentAuthorMap::default();
        for (id, group) in &graph.data.presentation.groups {
            entries = entries.inserted(*id, group.clone()).0;
        }
        groups = groups.inserted(graph.id, entries).0;
    }
    let current_members = current_members::CurrentMembers::cold(definition)?;
    let node_indexes = if indexed {
        Some(node_insert::NodeIndexes::cold_for(
            definition,
            definition_headers,
        )?)
    } else {
        None
    };
    let wires = if indexed {
        Some(wire_state::ProgramWires::cold(definition)?)
    } else {
        None
    };
    let registry = environment
        .as_ref()
        .map(|env| env.registry_lease())
        .unwrap_or_else(|| Arc::new(BlueprintNodeRegistry::new()));
    let (profiles, aux_native, retained_native, author_document_native) = if let Some(indexes) =
        &node_indexes
    {
        let profiles = node_budget::create_profiles(
            asset,
            definition,
            environment
                .as_ref()
                .ok_or_else(|| invalid("creation source environment missing"))?,
            opening.as_ref().map_or(
                node_budget::type_resolution_cost::TypeResolutionMetrics::default(),
                |(_, resolution, _)| *resolution,
            ),
        )?;
        let doc_native = match &document {
            Document::Program(d) => node_budget::native(d, false)?,
            Document::Definition(d) => node_budget::native(d, false)?,
            _ => unreachable!(),
        };
        let mut aux_native = 0u64;
        for v in &definition.variables {
            aux_native = node_budget::sum(&[aux_native, node_budget::variable_native(v)?, 1024])?;
        }
        for v in &definition.interfaces {
            aux_native = node_budget::sum(&[aux_native, node_budget::interface_native(v)?, 1024])?;
        }
        for graph in &definition.graphs {
            for group in graph.data.presentation.groups.values() {
                aux_native =
                    node_budget::sum(&[aux_native, node_budget::native(group, true)?, 512])?;
            }
        }
        let retained_native = node_budget::sum(&[
            doc_native,
            indexes.payload_native(),
            node_budget::members(indexes.live_count(), 0)?,
            aux_native,
            environment
                .as_ref()
                .ok_or_else(|| invalid("root environment missing"))?
                .retained_upper()?,
            node_budget::profiles_native(&profiles)?,
            node_budget::native(&references, false)?,
            node_budget::native(&required_enabled, false)?,
            node_budget::map::<GraphId, NodeMembers>(definition.graphs.len())?,
            bytes.len() as u64,
            // backing 字节仍完整计入；共享只消重复分配，不发行预算信用。
            original
                .as_ref()
                .map_or(0, |_| OriginalBytes::shared_allocation_upper()),
            std::mem::size_of::<BlueprintDefinition>() as u64
                + std::mem::size_of::<Base>() as u64
                + 4096,
        ])?;
        (profiles, aux_native, retained_native, doc_native)
    } else {
        (node_budget::CreateProfiles::default(), 0, 0, 0)
    };
    let headers = definition_headers
        .then(|| definition_headers::Headers::cold(definition))
        .transpose()?;
    let mut opened = Working {
        library_epoch: None,
        witness_shapes: matches!(opening_root, Some(node_budget::OpeningRoot::Definition))
            .then(|| definition_record_witness::WitnessRowShapes::cold(definition).map(Arc::new))
            .transpose()?,
        headers,
        current_members,
        groups,
        variables,
        interfaces,
        encoded_upper_bound: canonical_len,
        text_bytes,
        schema,
        node_tables: node_tables.clone(),
        node_indexes,
        signature_metrics: None,
        signature_native: 0,
        wires: wires.clone(),
        aux_native,
        retained_native: 0,
        changed_nodes: PersistentAuthorMap::default(),
        collection_edit_stats: CollectionEditStats::default(),
        base: Arc::new(Base {
            asset,
            document,
            original: original.map_or_else(
                || OriginalBytes::Owned(bytes.to_vec()),
                OriginalBytes::Shared,
            ),
            locations,
            initial_nodes: node_tables,
            initial_wires: wires,
            required_enabled,
            references,
            registry,
            retained_native,
            author_document_native,
            create_profiles: profiles,
            environment,
        }),
    };
    if indexed {
        let (metrics, native) = signature_construction::build(opened.base.clone())?;
        opened.signature_metrics = Some(metrics);
        opened.signature_native = native;
        let mut meter = node_projection_metrics::MeasurementMeter::new(
            opening.as_ref().expect("opening credit").2,
        );
        let lookup = opened.signature_metrics.as_ref().expect("cold cache");
        let definition = opened.base.document.definition();
        let environment = opened.base.environment.as_ref().expect("cold environment");
        let indexes = opened.node_indexes.as_mut().expect("cold indexes");
        for graph in &definition.graphs {
            for node in &graph.data.nodes {
                let key = (graph.id, node.id);
                let projection = node_projection_metrics::measure_body(
                    asset,
                    definition,
                    graph.id,
                    node,
                    &opened.base.registry,
                    indexes
                        .node_compact_bytes(key)
                        .ok_or_else(|| invalid("cold record metric missing"))?
                        as u64,
                    environment.row_schema(),
                    lookup,
                    |c| meter.reserve(c),
                )?;
                indexes.set_projection(key, projection)?;
            }
        }
    }
    opened.refresh_retained_native()?;
    if indexed {
        let bound = &opening.as_ref().expect("Program opening analysis").0;
        if opened.retained_native > bound.resident_bytes {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::BudgetExceeded,
                "Blueprint opened native root exceeds prepaid shape bound",
            ));
        }
    }
    Ok(Arc::new(opened))
}

/// A caller that already owns an enclosing prepare can consume the *actual*
/// candidate on its stack. No publication, shared cache or replay token.
pub(super) fn capture_definition_candidate(out: Option<&mut Option<Working>>, candidate: Working) {
    if let Some(out) = out {
        *out = Some(candidate);
    }
}
