use std::collections::{BTreeMap, HashMap};

use super::Uuid;

pub(super) const MAX_ROWS: usize = 4096;
const MAX_TEXT_BYTES: usize = 512 * 1024;
pub(super) const PAGE_SIZE: usize = 64;
pub(super) const MAX_READS: usize = 8;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VariableInspectorContextKind {
    Paused,
    Waiting,
    Fault,
}

/// The authorized view of one selected frame, invocation, or history entry.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VariableInspectorContext {
    /// Fresh ID for every selected source/lease generation, including a return to a prior frame.
    pub id: Uuid,
    /// Stable while switching frames of the same capture. Changes on a new pause.
    pub capture: Uuid,
    /// Changes on Run, instance, or disclosure permission changes.
    pub comparison_session: Uuid,
    pub kind: VariableInspectorContextKind,
    pub reason: String,
    pub instance: String,
    pub frame: Option<String>,
}

impl VariableInspectorContext {
    pub(super) fn validate(&self) -> Result<(), VariableInspectorModelError> {
        check_budget(
            0,
            self.reason
                .len()
                .saturating_add(self.instance.len())
                .saturating_add(self.frame.as_ref().map_or(0, String::len)),
        )
    }
}

/// Display data already authorized and formatted by the source.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum VariableInspectorValue {
    Group,
    /// A public scalar with an exact, canonical representation for comparison.
    Public(String),
    /// A display summary whose underlying value cannot be compared by the widget.
    Summary(String),
    Null,
    Unevaluated,
    Unavailable,
    Hidden,
    Truncated,
}

impl VariableInspectorValue {
    pub(super) fn text(&self) -> &str {
        match self {
            Self::Group => "",
            Self::Public(text) | Self::Summary(text) => text,
            Self::Null => "空值",
            Self::Unevaluated => "未求值",
            Self::Unavailable => "不可用",
            Self::Hidden => "已隐藏",
            Self::Truncated => "已截断",
        }
    }

    pub(super) fn is_comparable(&self) -> bool {
        matches!(self, Self::Public(_) | Self::Null)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VariableInspectorChildren {
    Complete,
    Lazy,
    /// A source-owned continuation cursor.
    More(u64),
}

impl VariableInspectorChildren {
    pub(super) fn cursor(self) -> Option<Option<u64>> {
        match self {
            Self::Complete => None,
            Self::Lazy => Some(None),
            Self::More(cursor) => Some(Some(cursor)),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VariableInspectorRow {
    /// A stable identity, including the field path for nested values.
    pub id: Uuid,
    pub parent: Option<Uuid>,
    pub name: String,
    pub type_name: String,
    pub value: VariableInspectorValue,
    /// Complete source-owned identity of the comparison scope. Locals additionally
    /// require the same surviving frame and invocation. None disables comparison.
    pub comparison_scope: Option<Uuid>,
    pub children: VariableInspectorChildren,
    pub default_expanded: bool,
}

impl VariableInspectorRow {
    pub(super) fn read_cursor(&self) -> Option<Option<u64>> {
        (self.value != VariableInspectorValue::Hidden)
            .then(|| self.children.cursor())
            .flatten()
    }

    pub(super) fn comparison(&self) -> Option<Comparison> {
        let scope = self
            .comparison_scope
            .filter(|_| self.value.is_comparable())?;
        Some(Comparison {
            scope,
            type_name: self.type_name.clone(),
            value: self.value.clone(),
        })
    }
}

pub(super) struct Comparison {
    pub(super) scope: Uuid,
    pub(super) type_name: String,
    pub(super) value: VariableInspectorValue,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VariableInspectorRequest {
    pub id: Uuid,
    pub context: Uuid,
    pub parent: Uuid,
    pub cursor: Option<u64>,
    pub limit: usize,
}

/// A page of authorized rows in parent-first order. Each top-level row in the
/// page is a child of the request's parent. Descendants may accompany the page.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VariableInspectorPage {
    pub rows: Vec<VariableInspectorRow>,
    pub next_cursor: Option<u64>,
}

/// Errors shown as fixed labels. Sources never pass raw diagnostics to the view.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VariableInspectorReadError {
    Unavailable,
    PermissionDenied,
    Failed,
    BudgetExceeded,
}

impl VariableInspectorReadError {
    pub(super) fn text(self) -> &'static str {
        match self {
            Self::Unavailable => "当前数据不可读取",
            Self::PermissionDenied => "查看权限已失效",
            Self::Failed => "读取失败",
            Self::BudgetExceeded => "已达到查看器缓存上限",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VariableInspectorAction {
    SelectionChanged(Option<Uuid>),
    Read(VariableInspectorRequest),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum VariableInspectorModelError {
    #[error("duplicate variable inspector row {0}")]
    DuplicateRow(Uuid),
    #[error("variable inspector row {0} must follow its parent in the same snapshot or page")]
    InvalidParent(Uuid),
    #[error("variable inspector page exceeds the requested range or repeats a continuation")]
    InvalidPage,
    #[error("variable inspector display cache budget exceeded")]
    BudgetExceeded,
}

#[derive(Default)]
pub(super) struct Rows {
    pub(super) entries: Vec<VariableInspectorRow>,
    pub(super) by_id: HashMap<Uuid, usize>,
    pub(super) type_markers: HashMap<Uuid, eui::ThemedMarker>,
    text_bytes: usize,
}

impl Rows {
    pub(super) fn new(
        entries: Vec<VariableInspectorRow>,
    ) -> Result<Self, VariableInspectorModelError> {
        let (by_id, text_bytes) = validate_rows(&entries, None, 0, 0)?;
        Ok(Self {
            entries,
            by_id,
            type_markers: HashMap::new(),
            text_bytes,
        })
    }

    pub(super) fn attach_markers(
        &mut self,
        first: usize,
        markers: BTreeMap<Uuid, eui::ThemedMarker>,
    ) {
        if markers.is_empty() {
            return;
        }
        for row in &self.entries[first..] {
            if !row.type_name.is_empty()
                && let Some(&marker) = markers.get(&row.id)
            {
                self.type_markers.insert(row.id, marker);
            }
        }
    }

    pub(super) fn get(&self, id: Uuid) -> Option<&VariableInspectorRow> {
        self.by_id.get(&id).map(|&index| &self.entries[index])
    }

    pub(super) fn is_full(&self) -> bool {
        self.entries.len() >= MAX_ROWS || self.text_bytes >= MAX_TEXT_BYTES
    }

    pub(super) fn apply_page(
        &mut self,
        request: VariableInspectorRequest,
        page: VariableInspectorPage,
    ) -> Result<(), VariableInspectorModelError> {
        check_budget(
            self.entries.len().saturating_add(page.rows.len()),
            self.text_bytes,
        )?;
        let direct_count = page
            .rows
            .iter()
            .filter(|row| row.parent == Some(request.parent))
            .count();
        if direct_count > request.limit
            || (page.next_cursor.is_some()
                && (page.rows.is_empty() || page.next_cursor == request.cursor))
        {
            return Err(VariableInspectorModelError::InvalidPage);
        }
        let (by_id, text_bytes) = validate_rows(
            &page.rows,
            Some((self, request.parent)),
            self.entries.len(),
            self.text_bytes,
        )?;
        let parent_index = self.by_id[&request.parent];
        self.entries[parent_index].children = page.next_cursor.map_or(
            VariableInspectorChildren::Complete,
            VariableInspectorChildren::More,
        );
        self.entries.extend(page.rows);
        self.by_id.extend(by_id);
        self.text_bytes = text_bytes;
        Ok(())
    }
}

fn check_budget(row_count: usize, text_bytes: usize) -> Result<(), VariableInspectorModelError> {
    if row_count > MAX_ROWS || text_bytes > MAX_TEXT_BYTES {
        return Err(VariableInspectorModelError::BudgetExceeded);
    }
    Ok(())
}

fn validate_rows(
    rows: &[VariableInspectorRow],
    page: Option<(&Rows, Uuid)>,
    existing_count: usize,
    mut text_bytes: usize,
) -> Result<(HashMap<Uuid, usize>, usize), VariableInspectorModelError> {
    let row_count = existing_count.saturating_add(rows.len());
    check_budget(row_count, text_bytes)?;
    let mut by_id = HashMap::with_capacity(rows.len());
    for (index, row) in rows.iter().enumerate() {
        let valid_parent = match (page, row.parent) {
            (Some((_, expected)), Some(parent)) if expected == parent => true,
            (_, Some(parent)) => by_id.get(&parent).is_some_and(|&parent: &usize| {
                rows[parent - existing_count].value != VariableInspectorValue::Hidden
            }),
            (None, None) => true,
            (Some(_), None) => false,
        };
        if !valid_parent {
            return Err(VariableInspectorModelError::InvalidParent(row.id));
        }
        if by_id.insert(row.id, existing_count + index).is_some()
            || page.is_some_and(|(source, _)| source.by_id.contains_key(&row.id))
        {
            return Err(VariableInspectorModelError::DuplicateRow(row.id));
        }
        text_bytes = text_bytes
            .saturating_add(row.name.len())
            .saturating_add(row.type_name.len())
            .saturating_add(row.value.text().len());
        check_budget(row_count, text_bytes)?;
    }
    Ok((by_id, text_bytes))
}
