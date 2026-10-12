//! Resolve personal author identities against one immutable run, never an editor view.
use super::{BreakpointConfiguration, BreakpointTarget, MAX_PAGE_RECORDS};
use blueprint::{DebugGranularity, DebugPolicy, DefinitionSourceKey, SourceLocation};
use std::collections::BTreeMap;

const MAX_BOUND_LOCATIONS: usize = 16_384;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BreakpointBinding {
    pub target: BreakpointTarget,
    pub enabled: bool,
    pub bound_sources: Vec<DefinitionSourceKey>,
    pub unbound_sources: Vec<DefinitionSourceKey>,
}

pub(crate) struct FrozenBreakpointBindings {
    pub generation: u64,
    pub policies: Vec<(DefinitionSourceKey, DebugPolicy)>,
    pub records: Vec<BreakpointBinding>,
}

pub(crate) fn bind_configuration(
    configuration: &BreakpointConfiguration,
    input: &crate::run_compile::PreparedRunInput,
) -> Result<FrozenBreakpointBindings, String> {
    if configuration.project() != input.frozen.project {
        return Err("breakpoint configuration belongs to another project".into());
    }
    let mut catalog = Vec::new();
    if configuration.len() != 0 {
        for program in input.programs.values() {
            let source = program
                .definition_source
                .ok_or("compiled breakpoint source has no frozen code identity")?;
            if source.resource.project != program.owner.project
                || source.resource.resource != program.owner.resource
                || source.definition != program.owner.definition
            {
                return Err("compiled breakpoint owner differs from frozen code identity".into());
            }
            catalog.push((
                source,
                program
                    .debug_sites()
                    .into_iter()
                    .map(|site| site.source)
                    .collect(),
            ));
        }
    }
    let bound = bind_catalog(configuration, catalog)?;
    for program in input.programs.values() {
        if let Some((_, policy)) = bound
            .policies
            .iter()
            .find(|(source, _)| Some(*source) == program.definition_source)
        {
            program.validate_debug_policy(policy)?;
        }
    }
    Ok(bound)
}

fn bind_catalog(
    configuration: &BreakpointConfiguration,
    catalog: Vec<(DefinitionSourceKey, Vec<SourceLocation>)>,
) -> Result<FrozenBreakpointBindings, String> {
    let mut programs = BTreeMap::new();
    for (source, locations) in catalog {
        let mut nodes = BTreeMap::new();
        for location in locations {
            let node = location.node.ok_or("debug site has no author node")?;
            if location.owner.project != source.resource.project
                || location.owner.resource != source.resource.resource
                || location.owner.definition != source.definition
                || location.pin.is_some()
                || location.port.is_some()
            {
                return Err("debug site does not belong to its exact code source".into());
            }
            nodes.insert((location.graph, node), location);
        }
        if let Some(previous) = programs.insert(source, nodes.clone()) {
            if previous != nodes {
                return Err("one frozen code source has conflicting executable catalogs".into());
            }
        }
    }
    let mut policies: BTreeMap<DefinitionSourceKey, DebugPolicy> = BTreeMap::new();
    let mut records = Vec::new();
    let mut offset = 0;
    let mut count = 0;
    loop {
        let page = configuration
            .page(
                configuration.project(),
                configuration.generation(),
                offset,
                MAX_PAGE_RECORDS,
            )
            .map_err(|error| error.to_string())?;
        for record in page.records {
            let mut binding = BreakpointBinding {
                target: record.target,
                enabled: record.enabled,
                bound_sources: Vec::new(),
                unbound_sources: Vec::new(),
            };
            if record.enabled {
                for (source, nodes) in &programs {
                    if source.resource.project != record.target.project.into_raw()
                        || source.resource.resource != record.target.asset.into_raw()
                        || source.definition != record.target.definition
                    {
                        continue;
                    }
                    if let Some(location) = nodes.get(&(record.target.graph, record.target.node)) {
                        count += 1;
                        if count > MAX_BOUND_LOCATIONS {
                            return Err("frozen breakpoint binding budget exceeded".into());
                        }
                        let policy = policies.entry(*source).or_insert_with(|| DebugPolicy {
                            source: Some(*source),
                            granularity: DebugGranularity::Node,
                            ..Default::default()
                        });
                        policy.breakpoints.push(location.clone());
                        binding.bound_sources.push(*source);
                    } else {
                        binding.unbound_sources.push(*source);
                    }
                }
            }
            records.push(binding);
        }
        let Some(next) = page.next_offset else { break };
        offset = next;
    }
    Ok(FrozenBreakpointBindings {
        generation: configuration.generation(),
        policies: policies.into_iter().collect(),
        records,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::debug_breakpoints::BreakpointRecord;
    use blueprint::{FrozenResourceRef, ResourceKind, ResourceVersion, SourceOwner};
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};

    fn fixture() -> (
        BreakpointConfiguration,
        BreakpointRecord,
        DefinitionSourceKey,
        SourceLocation,
    ) {
        let mut ids = SequenceIdGenerator::new(1);
        let project: db::ProjectId = ids.generate();
        let record = BreakpointRecord {
            target: BreakpointTarget {
                project,
                asset: ids.generate(),
                definition: ids.generate(),
                graph: ids.generate(),
                node: ids.generate(),
            },
            enabled: true,
        };
        let source = DefinitionSourceKey {
            resource: FrozenResourceRef {
                project: project.into_raw(),
                resource: record.target.asset.into_raw(),
                kind: ResourceKind::Blueprint,
                version: ResourceVersion::Author {
                    project_revision: 1,
                    document_revision: 1,
                    fingerprint: [1; 32],
                },
            },
            definition: record.target.definition,
        };
        let location = SourceLocation {
            owner: SourceOwner {
                project: source.resource.project,
                resource: source.resource.resource,
                definition: source.definition,
            },
            graph: record.target.graph,
            node: Some(record.target.node),
            pin: None,
            port: None,
        };
        let mut configuration = BreakpointConfiguration::new(project);
        configuration.set(0, record).unwrap();
        (configuration, record, source, location)
    }

    #[test]
    fn duplicate_instances_share_one_exact_node_policy() {
        let (configuration, _, source, location) = fixture();
        let result = bind_catalog(
            &configuration,
            vec![
                (source, vec![location.clone()]),
                (source, vec![location.clone()]),
            ],
        )
        .unwrap();
        assert_eq!(result.generation, 1);
        assert_eq!(result.policies.len(), 1);
        assert_eq!(result.policies[0].1.source, Some(source));
        assert_eq!(result.policies[0].1.granularity, DebugGranularity::Node);
        assert_eq!(result.policies[0].1.breakpoints, vec![location]);
        assert_eq!(result.records[0].bound_sources, vec![source]);
    }

    #[test]
    fn a_missing_node_in_one_version_never_borrows_another_versions_site() {
        let (configuration, _, source, location) = fixture();
        let mut other = source;
        other.resource.version = ResourceVersion::Author {
            project_revision: 2,
            document_revision: 2,
            fingerprint: [2; 32],
        };
        let result = bind_catalog(
            &configuration,
            vec![(source, vec![location]), (other, vec![])],
        )
        .unwrap();
        assert_eq!(result.policies.len(), 1);
        assert_eq!(result.policies[0].0, source);
        assert_eq!(result.records[0].bound_sources, vec![source]);
        assert_eq!(result.records[0].unbound_sources, vec![other]);
    }

    #[test]
    fn foreign_host_resource_and_disabled_records_cannot_arm_code() {
        let (mut configuration, mut record, mut source, mut location) = fixture();
        let mut ids = SequenceIdGenerator::new(100);
        let host: db::AssetId = ids.generate();
        source.resource.resource = host.into_raw();
        location.owner.resource = host.into_raw();
        let result = bind_catalog(&configuration, vec![(source, vec![location])]).unwrap();
        assert!(result.policies.is_empty());
        assert!(result.records[0].bound_sources.is_empty());
        record.enabled = false;
        configuration.set(1, record).unwrap();
        let result = bind_catalog(&configuration, Vec::new()).unwrap();
        assert!(!result.records[0].enabled);
        assert!(result.policies.is_empty());
        assert_eq!(configuration.len(), 1);
    }

    #[test]
    fn inconsistent_code_catalogs_are_rejected_without_changing_configuration() {
        let (configuration, _, source, location) = fixture();
        let before = configuration.clone();
        assert!(
            bind_catalog(
                &configuration,
                vec![(source, vec![location]), (source, vec![]),]
            )
            .is_err()
        );
        assert_eq!(configuration, before);
    }
}
