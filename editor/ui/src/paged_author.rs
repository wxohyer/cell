//! UI author pages for integration with the document-addressed Project format.
//! These are frozen representations. Project owns permission, revision,
//! publication and installation of the returned author candidate.

use crate::behavior::{UiBehaviorResource, UiBehaviorTarget};
use crate::layout_document::{
    LAYOUT_DOCUMENT_SCHEMA_VERSION, LayoutBudget, LayoutDocument, UI_SCHEMA_ID, UiLayoutNode,
};
use crate::owning_working::UiOwningWorking;
use crate::project_adapter::layout_adapter::{validate_current_document, with_document_registry};
use crate::property_effect::{budget, invalid, node_ref};
use crate::resource_instance::UiPublicSlot;
use crate::{UiNodeId, UiProjectAdapter, UiPublicSlotId};
use blueprint_definition::BehaviorAttachment;
use cell_project::{
    ProjectCommandError, ProjectDomainDeltaResult, ProjectDomainWorkingState, ProjectErrorCode,
};
use cell_semantics::{SemanticActionRequest, SemanticValue};
use db::AssetId;
use serde::{Deserialize, Serialize};
use std::{borrow::Cow, collections::BTreeMap, sync::Arc};

pub(crate) mod project;
#[cfg(test)]
mod tests;
mod widgets;

type Result<T> = std::result::Result<T, ProjectCommandError>;
pub const UI_AUTHOR_PAGE_MAX_BYTES: usize = 64 << 10;
const HEADER_BYTES: usize = 26;
const CHUNK_BYTES: usize = UI_AUTHOR_PAGE_MAX_BYTES - HEADER_BYTES;
const MAX_IMAGE_BYTES: usize = 16 << 20;
const WIDGETS_PER_GROUP: usize = 32;
const TARGET_WIDGET_BYTES: usize = 48 << 10;

#[derive(Clone, Copy)]
#[repr(u8)]
enum PageRole {
    Shell = 1,
    Widgets = 2,
    Attachment = 3,
    GraphInventory = 4,
}

/// Layout metadata, sorted widget page groups and the separately addressed
/// existing behavior attachment. Referenced assets are still resolved by Project.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UiPagedAuthorImage {
    pub shell: Vec<Vec<u8>>,
    pub widgets: Vec<UiWidgetPage>,
    pub attachment: Option<Vec<Vec<u8>>>,
}

/// Groups of ordinary widgets fit in a single page. An unusually large widget
/// has continuation pages and occupies its own group at initial encoding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UiWidgetPage {
    pub first: UiNodeId,
    pub last: UiNodeId,
    pub chunks: Vec<Vec<u8>>,
}

#[derive(Clone, Copy)]
struct WidgetPageView<'a> {
    first: UiNodeId,
    last: UiNodeId,
    chunks: &'a [Vec<u8>],
}

/// The unchanged page groups and attachment need no payload reads or writes.
/// `replacement` is the complete domain payload write set for this local edit.
pub struct UiPagedPropertyChange {
    pub candidate: Arc<dyn ProjectDomainWorkingState>,
    pub result: ProjectDomainDeltaResult,
    pub replacement: Option<UiWidgetPage>,
}

#[derive(Serialize)]
struct ShellRef<'a> {
    title: &'a str,
    root: UiNodeId,
    stylesheet: &'a str,
    public_slots: &'a BTreeMap<UiPublicSlotId, UiPublicSlot>,
    plot_curves: &'a [cell_ui::plot::PlotCurveBinding],
    #[serde(skip_serializing_if = "slice_empty")]
    property_bindings: &'a [cell_ui::binding::UiPropertyBinding],
}

fn slice_empty<T>(value: &&[T]) -> bool {
    value.is_empty()
}

/// UI root, styles and interface metadata available before loading widgets or
/// the embedded attachment. A complete author open validates their relations.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UiPagedAuthorShell {
    pub title: String,
    pub root: UiNodeId,
    pub stylesheet: String,
    #[serde(deserialize_with = "crate::resource_instance::unique_map")]
    pub public_slots: BTreeMap<UiPublicSlotId, UiPublicSlot>,
    pub plot_curves: Vec<cell_ui::plot::PlotCurveBinding>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub property_bindings: Vec<cell_ui::binding::UiPropertyBinding>,
}

impl UiPagedAuthorShell {
    pub fn decode(asset: AssetId, chunks: &[Vec<u8>]) -> Result<Self> {
        serde_json::from_slice(&open_chunks(asset, PageRole::Shell, chunks)?).map_err(invalid)
    }
}

impl UiWidgetPage {
    fn view(&self) -> WidgetPageView<'_> {
        WidgetPageView {
            first: self.first,
            last: self.last,
            chunks: &self.chunks,
        }
    }

    /// Decode one grouped range independently of metadata and behavior payloads.
    pub fn widgets(&self, asset: AssetId) -> Result<Vec<UiLayoutNode>> {
        self.view().widgets(asset)
    }
}

impl WidgetPageView<'_> {
    fn widgets(&self, asset: AssetId) -> Result<Vec<UiLayoutNode>> {
        let payload = open_chunks(asset, PageRole::Widgets, self.chunks)?;
        let roots = widgets::decode_group(&payload)?;
        if roots.first().map(|node| node.id) != Some(self.first)
            || roots.last().map(|node| node.id) != Some(self.last)
        {
            return Err(invalid("UI widget page range does not match its contents"));
        }
        Ok(roots)
    }
}

impl UiProjectAdapter {
    pub fn encode_paged_author(
        &self,
        asset: AssetId,
        source: &LayoutDocument,
    ) -> Result<UiPagedAuthorImage> {
        validate_layout(source)?;
        self.pack_layout_pages(asset, source)
    }

    fn pack_layout_pages(
        &self,
        asset: AssetId,
        source: &LayoutDocument,
    ) -> Result<UiPagedAuthorImage> {
        let shell = ShellRef {
            title: &source.title,
            root: source.root,
            stylesheet: &source.stylesheet,
            public_slots: &source.public_slots,
            plot_curves: &source.plot_curves,
            property_bindings: &source.property_bindings,
        };
        let groups = pack_widget_rows(
            asset,
            source
                .nodes
                .values()
                .map(|node| Ok((node.id, widgets::encode_widget(node)?))),
        )?;
        let attachment = source
            .attachment
            .as_ref()
            .map(|attachment| {
                let bytes = serde_json::to_vec(attachment).map_err(invalid)?;
                write_chunks(asset, PageRole::Attachment, &bytes)
            })
            .transpose()?;
        let image = UiPagedAuthorImage {
            shell: write_chunks(
                asset,
                PageRole::Shell,
                &serde_json::to_vec(&shell).map_err(invalid)?,
            )?,
            widgets: groups,
            attachment,
        };
        image.check_extent()?;
        Ok(image)
    }

    /// Complete materialization for explicit export, validation or a legacy
    /// consumer. Local page reads use `UiWidgetPage::widgets` instead.
    pub fn decode_paged_author(
        &self,
        asset: AssetId,
        image: &UiPagedAuthorImage,
    ) -> Result<LayoutDocument> {
        let document = read_layout(
            asset,
            &image.shell,
            image.widgets.iter().map(UiWidgetPage::view),
            image.attachment.as_deref(),
        )?;
        validate_layout(&document)?;
        Ok(document)
    }

    /// Prepare against the Project-owned validated UI state and rewrite only
    /// the selected widget page. The existing reducer checks the field, exact
    /// author revision, layout, behavior impacts and complete Diff.
    pub fn prepare_paged_property_change(
        &self,
        asset: AssetId,
        revision: u64,
        source: &Arc<dyn ProjectDomainWorkingState>,
        page: &UiWidgetPage,
        request: &SemanticActionRequest,
    ) -> Result<UiPagedPropertyChange> {
        self.prepare_widget_page_change(asset, revision, source, page.view(), request)
    }

    fn prepare_widget_page_change(
        &self,
        asset: AssetId,
        revision: u64,
        source: &Arc<dyn ProjectDomainWorkingState>,
        page: WidgetPageView<'_>,
        request: &SemanticActionRequest,
    ) -> Result<UiPagedPropertyChange> {
        if request.operation.as_str() != "ui.property_set"
            || !matches!(request.arguments.get("ui.property_name"), Some(SemanticValue::Text(name)) if matches!(name.as_str(), "name" | "text" | "visible"))
        {
            return Err(unsupported(
                "paged UI edit requires an existing single-widget name, text or visibility command",
            ));
        }
        let id = node_ref(asset, &request.target)?;
        if id < page.first || id > page.last {
            return Err(invalid("UI property target is outside its selected page"));
        }
        let current = owning(source.as_ref(), asset)?;
        let previous = page.widgets(asset)?;
        let mut rows = Vec::with_capacity(previous.len());
        let mut target = None;
        for widget in previous {
            let original = current
                .raw_or_project(widget.id)
                .ok_or_else(|| conflict("UI page widget is absent from author state"))?;
            let bytes = widgets::encode_widget(&widget)?;
            if widgets::encode_widget(&original)? != bytes {
                return Err(conflict("UI widget page differs from author state"));
            }
            if widget.id == id {
                target = Some(rows.len());
            }
            rows.push((widget.id, bytes));
        }
        let target =
            target.ok_or_else(|| invalid("UI property target is absent from its selected page"))?;
        let result = current
            .prepare_action(asset, revision, request)?
            .ok_or_else(|| {
                unsupported("UI property change requires an unavailable complete adapter operation")
            })?;
        if result.diff.changes.is_empty()
            && result.reverse_diff.changes.is_empty()
            && current.is_noop_action(asset, revision, request, &result)?
        {
            return Ok(UiPagedPropertyChange {
                candidate: source.clone(),
                result,
                replacement: None,
            });
        }
        let candidate = current.transition(&result.delta, false)?;
        let next = owning(candidate.as_ref(), asset)?;
        let widget = next
            .raw_or_project(id)
            .ok_or_else(|| invalid("prepared UI property target disappeared"))?;
        rows[target].1 = widgets::encode_widget(&widget)?;
        let replacement = Some(write_widgets(asset, &rows)?);
        Ok(UiPagedPropertyChange {
            candidate,
            result,
            replacement,
        })
    }
}

impl UiPagedAuthorImage {
    /// Local selection consults only sorted range keys and returns one group.
    pub fn widget_page(&self, id: UiNodeId) -> Option<&UiWidgetPage> {
        let index = self.widgets.partition_point(|group| group.last < id);
        self.widgets.get(index).filter(|group| group.first <= id)
    }

    fn check_extent(&self) -> Result<()> {
        check_extent(
            &self.shell,
            self.widgets.iter().map(|group| group.chunks.as_slice()),
            self.attachment.as_deref(),
        )
    }
}

fn read_layout<'a>(
    asset: AssetId,
    shell: &[Vec<u8>],
    widgets: impl ExactSizeIterator<Item = WidgetPageView<'a>> + Clone,
    attachment: Option<&[Vec<u8>]>,
) -> Result<LayoutDocument> {
    check_extent(shell, widgets.clone().map(|group| group.chunks), attachment)?;
    let shell = UiPagedAuthorShell::decode(asset, shell)?;
    let mut nodes = BTreeMap::new();
    let mut previous = None;
    for group in widgets {
        if previous.is_some_and(|id| id >= group.first) {
            return Err(invalid("UI widget page ranges overlap or are unordered"));
        }
        for widget in group.widgets(asset)? {
            if nodes.len() == LayoutBudget::default().max_nodes {
                return Err(budget("UI paged document exceeds node limit"));
            }
            nodes.insert(widget.id, widget);
        }
        previous = Some(group.last);
    }
    let attachment = attachment
        .map(|chunks| {
            let bytes = open_chunks(asset, PageRole::Attachment, chunks)?;
            serde_json::from_slice::<BehaviorAttachment<UiBehaviorResource, UiBehaviorTarget>>(
                &bytes,
            )
            .map_err(invalid)
        })
        .transpose()?;
    Ok(LayoutDocument {
        plot_curves: shell.plot_curves,
        property_bindings: shell.property_bindings,
        attachment,
        public_slots: shell.public_slots,
        schema_version: LAYOUT_DOCUMENT_SCHEMA_VERSION,
        schema_id: UI_SCHEMA_ID.into(),
        title: shell.title,
        root: shell.root,
        nodes,
        stylesheet: shell.stylesheet,
    })
}

fn check_extent<'a>(
    shell: &'a [Vec<u8>],
    widgets: impl ExactSizeIterator<Item = &'a [Vec<u8>]>,
    attachment: Option<&'a [Vec<u8>]>,
) -> Result<()> {
    if widgets.len() > LayoutBudget::default().max_nodes {
        return Err(budget("too many UI widget page ranges"));
    }
    let payloads = std::iter::once(shell).chain(widgets).chain(attachment);
    let mut bytes = 0;
    for chunks in payloads {
        check_chunk_count(chunks.len())?;
        for chunk in chunks {
            if !(HEADER_BYTES + 1..=UI_AUTHOR_PAGE_MAX_BYTES).contains(&chunk.len()) {
                return Err(invalid("invalid UI author page extent"));
            }
            bytes += chunk.len();
            if bytes > MAX_IMAGE_BYTES {
                return Err(budget("UI paged document exceeds encoded byte limit"));
            }
        }
    }
    Ok(())
}

fn validate_layout(source: &LayoutDocument) -> Result<()> {
    let limit = LayoutBudget::default();
    with_document_registry(source, |registry, local| {
        validate_current_document(source, registry, limit, local)
    })?;
    crate::author_codec::measured_len_nodes(
        source,
        source.nodes.values(),
        source.attachment.as_ref(),
        None,
        limit.max_bytes,
    )
    .map_err(invalid)?;
    Ok(())
}

fn owning(state: &dyn ProjectDomainWorkingState, asset: AssetId) -> Result<&UiOwningWorking> {
    state
        .as_any()
        .and_then(|body| body.downcast_ref::<UiOwningWorking>())
        .filter(|root| root.owning_asset() == asset)
        .ok_or_else(|| invalid("UI owning state and document identity required"))
}

fn write_widgets(asset: AssetId, rows: &[(UiNodeId, Vec<u8>)]) -> Result<UiWidgetPage> {
    let first = rows
        .first()
        .ok_or_else(|| invalid("empty UI widget group"))?
        .0;
    let last = rows.last().unwrap().0;
    let payload = widgets::encode_group(rows)?;
    Ok(UiWidgetPage {
        first,
        last,
        chunks: write_chunks(asset, PageRole::Widgets, &payload)?,
    })
}

fn pack_widget_rows(
    asset: AssetId,
    rows: impl IntoIterator<Item = Result<(UiNodeId, Vec<u8>)>>,
) -> Result<Vec<UiWidgetPage>> {
    let mut all = Vec::new();
    let mut total_bytes = 2usize;
    for row in rows {
        let (id, encoded) = row?;
        total_bytes += encoded.len();
        all.push((id, encoded));
    }
    if all.is_empty() {
        return Ok(Vec::new());
    }
    let target_groups = all
        .len()
        .div_ceil(WIDGETS_PER_GROUP)
        .max(total_bytes.div_ceil(TARGET_WIDGET_BYTES))
        .max(1);
    let mut pages = Vec::with_capacity(target_groups);
    let mut cursor = 0;
    let mut groups_left = target_groups;
    while cursor < all.len() {
        let remaining = all.len() - cursor;
        let ideal_count = remaining
            .div_ceil(groups_left.max(1))
            .clamp(1, WIDGETS_PER_GROUP);
        let mut end = cursor;
        let mut bytes = 2usize;
        while end < all.len() && (end - cursor) < ideal_count {
            let next_len = all[end].1.len();
            if end > cursor && bytes + next_len > TARGET_WIDGET_BYTES {
                break;
            }
            bytes += next_len;
            end += 1;
        }
        pages.push(write_widgets(asset, &all[cursor..end])?);
        cursor = end;
        groups_left = groups_left.saturating_sub(1);
    }
    Ok(pages)
}

fn unsupported(message: &'static str) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::Unsupported, message)
}

fn conflict(message: &'static str) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::RevisionConflict, message)
}

fn prefix(asset: AssetId, role: PageRole, index: usize, count: usize) -> [u8; HEADER_BYTES] {
    let mut header = [0; HEADER_BYTES];
    header[0..6].copy_from_slice(&[b'C', b'U', b'I', b'2', 1, role as u8]);
    header[6..22].copy_from_slice(&asset.to_bytes());
    header[22..24].copy_from_slice(&(index as u16).to_le_bytes());
    header[24..26].copy_from_slice(&(count as u16).to_le_bytes());
    header
}

fn check_chunk_count(count: usize) -> Result<()> {
    if count == 0 || count > LayoutBudget::default().max_bytes.div_ceil(CHUNK_BYTES) {
        return Err(budget("UI page group exceeds continuation limit"));
    }
    Ok(())
}

fn write_chunks(asset: AssetId, role: PageRole, payload: &[u8]) -> Result<Vec<Vec<u8>>> {
    if payload.len() > LayoutBudget::default().max_bytes {
        return Err(budget("UI page group exceeds byte limit"));
    }
    let count = payload.len().div_ceil(CHUNK_BYTES);
    check_chunk_count(count)?;
    Ok(payload
        .chunks(CHUNK_BYTES)
        .enumerate()
        .map(|(index, bytes)| {
            let mut chunk = Vec::with_capacity(HEADER_BYTES + bytes.len());
            chunk.extend(prefix(asset, role, index, count));
            chunk.extend(bytes);
            chunk
        })
        .collect())
}

fn open_chunks(asset: AssetId, role: PageRole, chunks: &[Vec<u8>]) -> Result<Cow<'_, [u8]>> {
    check_chunk_count(chunks.len())?;
    let mut length = 0usize;
    for (index, chunk) in chunks.iter().enumerate() {
        let extent = chunk.len();
        if !(HEADER_BYTES + 1..=UI_AUTHOR_PAGE_MAX_BYTES).contains(&extent)
            || (index + 1 < chunks.len() && extent != UI_AUTHOR_PAGE_MAX_BYTES)
            || chunk[..HEADER_BYTES] != prefix(asset, role, index, chunks.len())
        {
            return Err(invalid("UI page owner, role, order or extent differs"));
        }
        length += extent - HEADER_BYTES;
    }
    if length > LayoutBudget::default().max_bytes {
        return Err(budget("UI page group exceeds byte limit"));
    }
    if let [chunk] = chunks {
        return Ok(Cow::Borrowed(&chunk[HEADER_BYTES..]));
    }
    let mut payload = Vec::with_capacity(length);
    for chunk in chunks {
        payload.extend_from_slice(&chunk[HEADER_BYTES..]);
    }
    Ok(Cow::Owned(payload))
}
