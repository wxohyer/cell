//! Mapping between the Project transport and the UI author page roles.
use super::*;
use cell_project::{
    ProjectDocumentPageChanges, ProjectDocumentPageSplice, ProjectDomainAdapter,
    ProjectDomainPrepareContext,
};
use cell_project::{ProjectDocumentPageEdit, ProjectDocumentPageGroup, ProjectDocumentPages};
use db::AssetKind;
use std::collections::BTreeSet;

pub(crate) fn encode(
    adapter: &UiProjectAdapter,
    asset: AssetId,
    kind: &AssetKind,
    bytes: &[u8],
) -> Result<ProjectDocumentPages> {
    require_ui(kind)?;
    let mut source =
        LayoutDocument::decode_fields(bytes, LayoutBudget::default()).map_err(invalid)?;
    validate_layout(&source)?;
    let attachment = source.attachment.take();
    let image = adapter.pack_layout_pages(asset, &source)?;
    let mut groups = Vec::with_capacity(image.widgets.len() + 2);
    groups.push(unkeyed(PageRole::Shell, image.shell));
    groups.extend(image.widgets.into_iter().map(widget_group));
    if let Some(attachment) = attachment {
        groups.extend(attachment_groups(asset, attachment, &[])?);
    }
    let pages = ProjectDocumentPages { groups };
    pages.validate_payload_extent(MAX_IMAGE_BYTES)?;
    Ok(pages)
}

pub(crate) fn decode_layout(
    asset: AssetId,
    kind: &AssetKind,
    pages: &ProjectDocumentPages,
) -> Result<LayoutDocument> {
    require_ui(kind)?;
    pages.validate_payload_extent(MAX_IMAGE_BYTES)?;
    let (shell, groups) = pages
        .groups
        .split_first()
        .ok_or_else(|| invalid("UI shell group missing"))?;
    let (widgets, attachment) =
        groups.split_at(groups.partition_point(|g| g.role == PageRole::Widgets as u8));
    let widget_pages = widgets
        .iter()
        .map(widget_view)
        .collect::<Result<Vec<_>>>()?;
    let mut layout = read_layout(
        asset,
        unkeyed_chunks(shell, PageRole::Shell)?,
        widget_pages.into_iter(),
        None,
    )?;
    layout.attachment = decode_attachment_groups(asset, attachment)?;
    Ok(layout)
}

pub(crate) fn prepare_edit(
    adapter: &UiProjectAdapter,
    asset: AssetId,
    revision: u64,
    source: &Arc<dyn ProjectDomainWorkingState>,
    pages: &ProjectDocumentPages,
    request: &SemanticActionRequest,
) -> Result<ProjectDocumentPageEdit> {
    let id = node_ref(asset, &request.target)?;
    let role = PageRole::Widgets as u8;
    let index = pages
        .groups
        .partition_point(|group| (group.role, group.last) < (role, id.to_bytes()));
    let group = pages
        .groups
        .get(index)
        .ok_or_else(|| invalid("UI property target has no page group"))?;
    let page = widget_view(group)?;
    let change = adapter.prepare_widget_page_change(asset, revision, source, page, request)?;
    Ok(ProjectDocumentPageEdit {
        candidate: change.candidate,
        result: change.result,
        replacement: change.replacement.map(|page| (index, widget_group(page))),
    })
}

/// A package call can add an exact dependency. Rebuild the validated owning
/// root and its references, then replace only the changed attachment groups.
pub(crate) fn prepare_library_call(
    adapter: &UiProjectAdapter,
    revision: u64,
    source: &Arc<dyn ProjectDomainWorkingState>,
    pages: &ProjectDocumentPages,
    request: &SemanticActionRequest,
    context: &ProjectDomainPrepareContext,
    sources: &cell_project::ProjectDomainDescriptors,
) -> Result<ProjectDocumentPageChanges> {
    let asset = context.asset();
    let current = owning(source.as_ref(), asset)?;
    if !adapter.supports_resource_action(request) || sources.project() != Some(context.project()) {
        return Err(invalid("UI library command or source project differs"));
    }
    let applied = blueprint_editor::behavior::author_identity::with_confirmed_behavior_ids(
        asset,
        revision,
        request,
        context,
        || adapter.apply_action_with_sources(asset, &current.encode(), revision, request, sources),
    )?;
    let candidate = adapter
        .open_working_state(asset, &applied.bytes)?
        .ok_or_else(|| invalid("UI library candidate missing"))?;
    let next = owning(candidate.as_ref(), asset)?;
    let mut updated = pages.clone();
    update_attachment_groups(asset, current, next, &mut updated)?;
    let splices = ProjectDocumentPageSplice::between(pages, updated);
    if splices.is_empty() {
        return Err(invalid("UI library call did not change the attachment"));
    }
    Ok(ProjectDocumentPageChanges {
        candidate,
        result: ProjectDomainDeltaResult {
            delta: serde_json::Value::Null,
            diff: applied.diff,
            reverse_diff: applied.reverse_diff,
        },
        splices,
    })
}

pub(crate) fn prepare_changes(
    asset: AssetId,
    revision: u64,
    source: &Arc<dyn ProjectDomainWorkingState>,
    pages: &ProjectDocumentPages,
    request: &SemanticActionRequest,
    context: &ProjectDomainPrepareContext,
) -> Result<ProjectDocumentPageChanges> {
    let current = owning(source.as_ref(), asset)?;
    let result = current
        .prepare_action_with_context(asset, revision, request, Some(context))?
        .ok_or_else(|| unsupported("UI command requires a different authoring capability"))?;
    if result.diff.changes.is_empty() && result.reverse_diff.changes.is_empty() {
        if !current.is_noop_action(asset, revision, request, &result)? {
            return Err(invalid(
                "UI command returned no changes without a no-op proof",
            ));
        }
        return Ok(ProjectDocumentPageChanges {
            candidate: source.clone(),
            result,
            splices: Vec::new(),
        });
    }
    let candidate = current.transition(&result.delta, false)?;
    let next = owning(candidate.as_ref(), asset)?;
    let rows = crate::owning_working::authoring_effect::changed_page_rows(asset, &result.delta)?;
    let mut updated = pages.clone();
    if rows.shell {
        let shell = updated
            .groups
            .first_mut()
            .ok_or_else(|| invalid("missing UI shell"))?;
        unkeyed_chunks(shell, PageRole::Shell)?;
        *shell = unkeyed(
            PageRole::Shell,
            write_chunks(
                asset,
                PageRole::Shell,
                &serde_json::to_vec(&next.page_shell()).map_err(invalid)?,
            )?,
        );
    }
    if rows.attachment {
        update_attachment_groups(asset, current, next, &mut updated)?;
    }
    update_widget_groups(asset, current, next, &mut updated.groups, rows.widgets)?;
    let splices = ProjectDocumentPageSplice::between(pages, updated);
    if splices.is_empty() {
        return Err(invalid("UI change does not alter any author page"));
    }
    Ok(ProjectDocumentPageChanges {
        candidate,
        result,
        splices,
    })
}

fn update_attachment_groups(
    asset: AssetId,
    current: &UiOwningWorking,
    next: &UiOwningWorking,
    updated: &mut ProjectDocumentPages,
) -> Result<()> {
    let start = updated
        .groups
        .partition_point(|g| g.role < PageRole::Attachment as u8);
    let existing = &updated.groups[start..];
    let Some(after) = next.page_attachment() else {
        updated.groups.truncate(start);
        return Ok(());
    };
    let split = after.inline_definition().filter(|definition| {
        existing
            .first()
            .is_some_and(|group| group.role == PageRole::GraphInventory as u8)
            || definition
                .graphs
                .iter()
                .map(|g| g.data.nodes.len())
                .sum::<usize>()
                > 32
    });
    let new_groups = if let Some(after_def) = split {
        let before_attachment = current.page_attachment();
        let (previous_graphs, header, parts) = match existing.split_first() {
            Some((header, parts)) if header.role == PageRole::GraphInventory as u8 => {
                let previous_graphs = before_attachment
                    .as_ref()
                    .and_then(|att| att.inline_definition())
                    .map(|def| def.graphs.as_slice())
                    .ok_or_else(|| invalid("missing UI paged attachment baseline"))?;
                (previous_graphs, Some(header), parts)
            }
            _ => (&[][..], None, &[][..]),
        };
        let mut native = parts.to_vec();
        for group in &mut native {
            group.role = group
                .role
                .checked_sub(GRAPH_ROLE_OFFSET)
                .ok_or_else(|| invalid("invalid attached graph page role"))?;
        }
        let mut graph_pages = blueprint_editor::update_definition_graph_pages(
            asset,
            previous_graphs,
            &after_def.graphs,
            &native,
        )?;
        for group in &mut graph_pages {
            group.role += GRAPH_ROLE_OFFSET;
        }
        let metadata = GraphInventory {
            attachment: BehaviorAttachment {
                slot_id: after.slot_id,
                source: blueprint_definition::BehaviorSource::Inline {
                    definition: Box::new(after_def.clone_without_graphs()),
                },
                slot: after.slot.clone(),
            },
            order: after_def.graphs.iter().map(|g| g.id).collect(),
        };
        let encoded_header = unkeyed(
            PageRole::GraphInventory,
            write_chunks(
                asset,
                PageRole::GraphInventory,
                &serde_json::to_vec(&metadata).map_err(invalid)?,
            )?,
        );
        graph_pages.insert(
            0,
            header
                .filter(|h| h.chunks == encoded_header.chunks)
                .cloned()
                .unwrap_or(encoded_header),
        );
        graph_pages
    } else {
        let encoded = unkeyed(
            PageRole::Attachment,
            write_chunks(
                asset,
                PageRole::Attachment,
                &serde_json::to_vec(&after).map_err(invalid)?,
            )?,
        );
        vec![
            existing
                .first()
                .filter(|g| {
                    existing.len() == 1
                        && g.role == PageRole::Attachment as u8
                        && g.chunks == encoded.chunks
                })
                .cloned()
                .unwrap_or(encoded),
        ]
    };
    updated.groups.splice(start.., new_groups);
    Ok(())
}

type Attachment = BehaviorAttachment<UiBehaviorResource, UiBehaviorTarget>;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct GraphInventory {
    attachment: Attachment,
    order: Vec<blueprint_definition::GraphId>,
}

// The host reserves roles 1..=4. Topology and node frames retain the
// Blueprint codec's original role inside each chunk.
const GRAPH_ROLE_OFFSET: u8 = 3;

fn attachment_groups(
    asset: AssetId,
    mut attachment: Attachment,
    previous_node_ends: &[[u8; 16]],
) -> Result<Vec<ProjectDocumentPageGroup>> {
    if let blueprint_definition::BehaviorSource::Inline { definition } = &mut attachment.source
        && definition
            .graphs
            .iter()
            .map(|g| g.data.nodes.len())
            .sum::<usize>()
            > 32
    {
        let graphs = std::mem::take(&mut definition.graphs);
        let order = graphs.iter().map(|g| g.id).collect();
        let metadata = GraphInventory { attachment, order };
        let role = PageRole::GraphInventory;
        let mut groups = vec![unkeyed(
            role,
            write_chunks(
                asset,
                role,
                &serde_json::to_vec(&metadata).map_err(invalid)?,
            )?,
        )];
        groups.extend(
            blueprint_editor::encode_definition_graph_pages(asset, graphs, previous_node_ends)?
                .into_iter()
                .map(|mut group| {
                    group.role += GRAPH_ROLE_OFFSET;
                    group
                }),
        );
        return Ok(groups);
    }
    let role = PageRole::Attachment;
    Ok(vec![unkeyed(
        role,
        write_chunks(
            asset,
            role,
            &serde_json::to_vec(&attachment).map_err(invalid)?,
        )?,
    )])
}

fn decode_attachment_groups(
    asset: AssetId,
    groups: &[ProjectDocumentPageGroup],
) -> Result<Option<Attachment>> {
    let Some((header, parts)) = groups.split_first() else {
        return Ok(None);
    };
    if header.role == PageRole::Attachment as u8 && parts.is_empty() {
        let role = PageRole::Attachment;
        let bytes = open_chunks(asset, role, unkeyed_chunks(header, role)?)?;
        return serde_json::from_slice(&bytes).map(Some).map_err(invalid);
    }
    let role = PageRole::GraphInventory;
    let bytes = open_chunks(asset, role, unkeyed_chunks(header, role)?)?;
    let GraphInventory {
        mut attachment,
        order,
    } = serde_json::from_slice(&bytes).map_err(invalid)?;
    let blueprint_definition::BehaviorSource::Inline { definition } = &mut attachment.source else {
        return Err(invalid("graph pages require an inline UI attachment"));
    };
    if !definition.graphs.is_empty() {
        return Err(invalid("UI attachment shell contains graph bodies"));
    }
    let mut pages = parts.to_vec();
    for group in &mut pages {
        group.role = group
            .role
            .checked_sub(GRAPH_ROLE_OFFSET)
            .ok_or_else(|| invalid("invalid attached graph page role"))?;
    }
    definition.graphs = blueprint_editor::decode_definition_graph_pages(asset, order, &pages)?;
    Ok(Some(attachment))
}

fn update_widget_groups(
    asset: AssetId,
    source: &UiOwningWorking,
    candidate: &UiOwningWorking,
    groups: &mut Vec<ProjectDocumentPageGroup>,
    ids: BTreeSet<UiNodeId>,
) -> Result<()> {
    if ids.is_empty() {
        return Ok(());
    }
    let widget_role = PageRole::Widgets as u8;
    let start = groups.partition_point(|g| g.role < widget_role);
    let end = groups.partition_point(|g| g.role <= widget_role);
    if start == end {
        return Err(invalid("UI author has no widget groups"));
    }
    let mut affected = BTreeMap::<usize, Vec<UiNodeId>>::new();
    for id in ids {
        let step = groups[start..end].partition_point(|g| g.last < id.to_bytes());
        affected
            .entry((start + step).min(end - 1))
            .or_default()
            .push(id);
    }
    let mut current_end = end;
    for (index, changed) in affected.into_iter().rev() {
        let mut records = BTreeMap::new();
        for node in widget_view(&groups[index])?.widgets(asset)? {
            records.insert(node.id, widgets::encode_widget(&node)?);
        }
        for id in changed {
            let original = source
                .raw_or_project(id)
                .map(|n| widgets::encode_widget(&n))
                .transpose()?;
            if records.get(&id) != original.as_ref() {
                return Err(conflict("changed UI widget differs from its source page"));
            }
            if let Some(node) = candidate.raw_or_project(id) {
                records.insert(id, widgets::encode_widget(&node)?);
            } else {
                records.remove(&id);
            }
        }
        let mut splice_range = index..=index;
        if records.len() < 8 && current_end.saturating_sub(start) > 1 {
            if index + 1 < current_end {
                let right = widget_view(&groups[index + 1])?.widgets(asset)?;
                if records.len() + right.len() <= WIDGETS_PER_GROUP {
                    for node in right {
                        records.insert(node.id, widgets::encode_widget(&node)?);
                    }
                    splice_range = index..=index + 1;
                }
            }
            if *splice_range.end() == index && index > start {
                let left = widget_view(&groups[index - 1])?.widgets(asset)?;
                if left.len() + records.len() <= WIDGETS_PER_GROUP {
                    for node in left {
                        records.insert(node.id, widgets::encode_widget(&node)?);
                    }
                    splice_range = index - 1..=index;
                }
            }
        }
        let removed = splice_range.end() - splice_range.start() + 1;
        let new_pages = pack_widget_rows(asset, records.into_iter().map(Ok))?;
        let added = new_pages.len();
        groups.splice(splice_range, new_pages.into_iter().map(widget_group));
        current_end = current_end + added - removed;
    }
    Ok(())
}

fn require_ui(kind: &AssetKind) -> Result<()> {
    if matches!(kind, AssetKind::Custom(kind) if kind == "ui") {
        Ok(())
    } else {
        Err(unsupported("UI author pages require a UI asset"))
    }
}

fn widget_group(page: UiWidgetPage) -> ProjectDocumentPageGroup {
    ProjectDocumentPageGroup {
        role: PageRole::Widgets as u8,
        first: page.first.to_bytes(),
        last: page.last.to_bytes(),
        chunks: page.chunks.into(),
    }
}

fn widget_view(group: &ProjectDocumentPageGroup) -> Result<WidgetPageView<'_>> {
    if group.role != PageRole::Widgets as u8 || group.first > group.last {
        return Err(invalid("UI widget group has the wrong role or key range"));
    }
    Ok(WidgetPageView {
        first: UiNodeId::from_bytes(group.first).map_err(invalid)?,
        last: UiNodeId::from_bytes(group.last).map_err(invalid)?,
        chunks: group.chunks.as_ref(),
    })
}

fn unkeyed(role: PageRole, chunks: Vec<Vec<u8>>) -> ProjectDocumentPageGroup {
    ProjectDocumentPageGroup {
        role: role as u8,
        first: [0; 16],
        last: [0; 16],
        chunks: chunks.into(),
    }
}

fn unkeyed_chunks(group: &ProjectDocumentPageGroup, role: PageRole) -> Result<&[Vec<u8>]> {
    if group.role != role as u8 || group.first != [0; 16] || group.last != [0; 16] {
        return Err(invalid("UI unkeyed group has the wrong role or key range"));
    }
    Ok(group.chunks.as_ref())
}
