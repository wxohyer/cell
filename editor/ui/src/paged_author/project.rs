//! Mapping between the Project transport and the UI author page roles.
use super::*;
use cell_project::{ProjectDocumentPageEdit, ProjectDocumentPageGroup, ProjectDocumentPages};
use db::AssetKind;

pub(crate) fn encode(
    adapter: &UiProjectAdapter,
    asset: AssetId,
    kind: &AssetKind,
    bytes: &[u8],
) -> Result<ProjectDocumentPages> {
    require_ui(kind)?;
    let source = LayoutDocument::decode_fields(bytes, LayoutBudget::default()).map_err(invalid)?;
    let image = adapter.encode_paged_author(asset, &source)?;
    let mut groups = Vec::with_capacity(image.widgets.len() + 2);
    groups.push(unkeyed(PageRole::Shell, image.shell));
    groups.extend(image.widgets.into_iter().map(widget_group));
    if let Some(chunks) = image.attachment {
        groups.push(unkeyed(PageRole::Attachment, chunks));
    }
    Ok(ProjectDocumentPages { groups })
}

pub(crate) fn decode_layout(
    asset: AssetId,
    kind: &AssetKind,
    pages: &ProjectDocumentPages,
) -> Result<LayoutDocument> {
    require_ui(kind)?;
    if pages.groups.len() > LayoutBudget::default().max_nodes + 2 {
        return Err(budget("too many UI author page groups"));
    }
    let (shell, mut widgets) = pages
        .groups
        .split_first()
        .ok_or_else(|| invalid("UI shell group missing"))?;
    let attachment = if let Some((last, prior)) = widgets.split_last()
        && last.role == PageRole::Attachment as u8
    {
        widgets = prior;
        Some(unkeyed_chunks(last, PageRole::Attachment)?)
    } else {
        None
    };
    let widget_pages = widgets
        .iter()
        .map(widget_view)
        .collect::<Result<Vec<_>>>()?;
    read_layout(
        asset,
        unkeyed_chunks(shell, PageRole::Shell)?,
        widget_pages.into_iter(),
        attachment,
    )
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
