use super::*;
use crate::history_objects::{AuthorCursor, EffectRef, HistoryBranchId, PublicationContextRef};
use db::ChangeSetId;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

pub type StructureError = PayloadError;
const MAX_SEQUENCE_HEIGHT: u16 = 32;
const MAX_STRUCTURE_OBJECTS: u64 = 3 * MAX_ACTIVE_ENTRIES; //1999 nodes+1000 entries+1 root

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HistorySequenceNodeV1 {
    pub header: PayloadHeaderV1,
    pub node: SequenceNodeBodyV1,
    pub declared_count: u64,
    pub declared_height: u16,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum SequenceNodeBodyV1 {
    Leaf {
        entry: EntryWithOriginRefV1,
    },
    Branch {
        left: HistorySequenceNodeRefV1,
        right: HistorySequenceNodeRefV1,
    },
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SequenceHeadV1 {
    #[serde(deserialize_with = "required_option")]
    pub node: Option<HistorySequenceNodeRefV1>,
    pub declared_count: u64,
}
impl SequenceHeadV1 {
    fn validate(&self, project: ProjectId) -> Result<(), PayloadError> {
        require(
            self.node.is_none() == (self.declared_count == 0),
            "head/count mismatch",
        )?;
        require(
            self.declared_count <= MAX_ACTIVE_ENTRIES,
            "head count profile",
        )?;
        if let Some(node) = &self.node {
            node.validate(project)?;
        }
        Ok(())
    }
}
/// Untrusted declarations only. Local arithmetic is not a complete closure
/// ledger, an approved live-baseline deduction or author admission.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeclaredHistoryAccountingV1 {
    pub policy_version: u32,
    pub entries: u64,
    pub unique_objects: u64,
    pub closure_logical_bytes: u64,
    pub shared_live_baseline_bytes: u64,
    pub charged_logical_bytes: u64,
}
impl DeclaredHistoryAccountingV1 {
    fn validate(&self, count: u64) -> Result<(), PayloadError> {
        require(self.policy_version == 1, "accounting policy")?;
        require(self.entries == count, "accounting entry declaration")?;
        let charged = self
            .closure_logical_bytes
            .checked_sub(self.shared_live_baseline_bytes)
            .ok_or(PayloadError::Invalid("accounting deduction arithmetic"))?;
        require(
            charged == self.charged_logical_bytes,
            "accounting charged arithmetic",
        )?;
        require(
            charged <= DECLARED_HISTORY_LOGICAL_BYTES,
            "accounting charge declaration",
        )?;
        require(
            self.unique_objects > 0 || self.closure_logical_bytes == 0,
            "accounting object declaration",
        )
    }
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HistorySequenceRootV1 {
    pub header: PayloadHeaderV1,
    pub undo: SequenceHeadV1,
    pub redo: SequenceHeadV1,
    pub branch: HistoryBranchId,
    pub position: AuthorCursor,
    pub publication_context: PublicationContextRef,
    pub declared_accounting: DeclaredHistoryAccountingV1,
}
impl sealed::Sealed for HistorySequenceNodeV1 {}
impl PayloadObjectV1 for HistorySequenceNodeV1 {
    const ROLE: PayloadRoleV1 = PayloadRoleV1::HistorySequenceNode;
    fn header(&self) -> &PayloadHeaderV1 {
        &self.header
    }
    fn validate_local(&self, limits: PayloadCodecLimitsV1) -> Result<(), PayloadError> {
        limits.validate()?;
        self.header.validate(Self::ROLE)?;
        require(
            self.declared_count > 0 && self.declared_count <= MAX_ACTIVE_ENTRIES,
            "node count profile",
        )?;
        require(
            self.declared_height > 0 && self.declared_height <= MAX_SEQUENCE_HEIGHT,
            "node height profile",
        )?;
        match &self.node {
            SequenceNodeBodyV1::Leaf { entry } => {
                entry.validate(self.header.project)?;
                require(
                    self.declared_count == 1 && self.declared_height == 1,
                    "leaf count/height",
                )
            }
            SequenceNodeBodyV1::Branch { left, right } => {
                left.validate(self.header.project)?;
                right.validate(self.header.project)?;
                require(
                    self.declared_count >= 2 && self.declared_height >= 2,
                    "branch count/height",
                )
            }
        }
    }
}
impl sealed::Sealed for HistorySequenceRootV1 {}
impl PayloadObjectV1 for HistorySequenceRootV1 {
    const ROLE: PayloadRoleV1 = PayloadRoleV1::HistorySequenceRoot;
    fn header(&self) -> &PayloadHeaderV1 {
        &self.header
    }
    fn validate_local(&self, limits: PayloadCodecLimitsV1) -> Result<(), PayloadError> {
        limits.validate()?;
        self.header.validate(Self::ROLE)?;
        self.undo.validate(self.header.project)?;
        self.redo.validate(self.header.project)?;
        let count = add(self.undo.declared_count, self.redo.declared_count)?;
        require(count <= MAX_ACTIVE_ENTRIES, "combined active entry count")?;
        self.publication_context
            .validate(self.header.project)
            .map_err(|_| PayloadError::Invalid("root publication context"))?;
        self.declared_accounting.validate(count)
    }
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExpectedSequenceHeadsV1 {
    pub undo: SequenceHeadV1,
    pub redo: SequenceHeadV1,
}

/// Source implementations must bound allocation/read size by the supplied exact
/// logical extent. The caller reserves the extent BEFORE this method. No writes.
pub trait ExactPayloadSourceV1 {
    fn read_exact(
        &mut self,
        reference: &PayloadObjectRefV1,
        max_logical_bytes: u64,
    ) -> Result<Vec<u8>, PayloadError>;
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StructureResolveBudgetV1 {
    pub max_objects: u64,
    pub max_cache_objects: u64,
    pub max_logical_bytes: u64,
    /// Lexical byte+token units plus each logical node/entry occurrence.
    pub max_work: u64,
    pub max_depth: u16,
    pub payload: PayloadCodecLimitsV1,
}
impl Default for StructureResolveBudgetV1 {
    fn default() -> Self {
        Self {
            max_objects: MAX_STRUCTURE_OBJECTS,
            max_cache_objects: MAX_STRUCTURE_OBJECTS,
            max_logical_bytes: DECLARED_HISTORY_LOGICAL_BYTES,
            max_work: 2 * DECLARED_HISTORY_LOGICAL_BYTES + MAX_STRUCTURE_OBJECTS,
            max_depth: MAX_SEQUENCE_HEIGHT,
            payload: PayloadCodecLimitsV1::default(),
        }
    }
}
impl StructureResolveBudgetV1 {
    fn validate(self) -> Result<(), PayloadError> {
        self.payload.validate()?;
        require(
            self.max_objects > 0 && self.max_objects <= MAX_STRUCTURE_OBJECTS,
            "structural object profile",
        )?;
        require(
            self.max_cache_objects <= MAX_STRUCTURE_OBJECTS,
            "structural cache profile",
        )?;
        require(
            self.max_logical_bytes > 0 && self.max_logical_bytes <= DECLARED_HISTORY_LOGICAL_BYTES,
            "structural byte profile",
        )?;
        require(
            self.max_work > 0
                && self.max_work <= 2 * DECLARED_HISTORY_LOGICAL_BYTES + MAX_STRUCTURE_OBJECTS,
            "structural work profile",
        )?;
        require(
            self.max_depth > 0 && self.max_depth <= MAX_SEQUENCE_HEIGHT,
            "structural depth profile",
        )
    }
}
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct StructuralUsageV1 {
    pub unique_objects: u64,
    pub logical_bytes: u64,
    pub work: u64,
    pub node_occurrences: u64,
    pub entry_occurrences: u64,
    pub cache_hits: u64,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StructuralEntryFactV1 {
    pub reference: EntryWithOriginRefV1,
    /// Logical facts only: verifier checks immutable entry-ID uniqueness, not
    /// logical ChangeSetId lineage/uniqueness or original command authority.
    pub change_set_id: ChangeSetId,
}
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct UnresolvedStrongRootsV1 {
    pub effects: Vec<EffectRef>,
    pub publication_contexts: Vec<PublicationContextRef>,
}
/// Source-bound STRUCTURE only. No Deserialize/Default/public constructor or
/// conversion from a DTO/ref: only the successful verifier constructs this.
/// It is not a ledger, current permission, author lineage or install capability.
///
/// A wire value cannot construct this proof:
/// ```compile_fail
/// use cell_project::history_payloads::VerifiedSequenceStructureV1;
/// let _: VerifiedSequenceStructureV1 = serde_json::from_str("{}").unwrap();
/// ```
#[derive(Debug)]
pub struct VerifiedSequenceStructureV1 {
    expected_project: ProjectId,
    root: HistorySequenceRootRefV1,
    heads: ExpectedSequenceHeadsV1,
    undo_entries: Vec<StructuralEntryFactV1>,
    redo_entries: Vec<StructuralEntryFactV1>,
    usage: StructuralUsageV1,
    unresolved: UnresolvedStrongRootsV1,
}
impl VerifiedSequenceStructureV1 {
    pub fn expected_project(&self) -> ProjectId {
        self.expected_project
    }
    pub fn root(&self) -> &HistorySequenceRootRefV1 {
        &self.root
    }
    pub fn heads(&self) -> &ExpectedSequenceHeadsV1 {
        &self.heads
    }
    pub fn undo_entries(&self) -> &[StructuralEntryFactV1] {
        &self.undo_entries
    }
    pub fn redo_entries(&self) -> &[StructuralEntryFactV1] {
        &self.redo_entries
    }
    pub fn usage(&self) -> StructuralUsageV1 {
        self.usage
    }
    pub fn unresolved(&self) -> &UnresolvedStrongRootsV1 {
        &self.unresolved
    }
}
enum Loaded {
    Node(HistorySequenceNodeV1),
    Entry(EntryWithOriginV1),
}
struct Resolver<'a, S> {
    project: ProjectId,
    source: &'a mut S,
    budget: StructureResolveBudgetV1,
    usage: StructuralUsageV1,
    cache: HashMap<PayloadObjectRefV1, Arc<Loaded>>,
    ancestry: HashSet<PayloadObjectRefV1>,
    seen_entries: HashSet<EntryWithOriginIdV1>,
    unresolved: UnresolvedStrongRootsV1,
    seen_strong: HashSet<(bool, ProjectId, BlobId, u32, u64)>,
    max_nodes: u64,
}
impl<S: ExactPayloadSourceV1> Resolver<'_, S> {
    fn work(&mut self, units: u64) -> Result<(), PayloadError> {
        let next = add(self.usage.work, units)?;
        if next > self.budget.max_work {
            return Err(PayloadError::Budget("aggregate work"));
        }
        self.usage.work = next;
        Ok(())
    }
    fn read(&mut self, reference: &PayloadObjectRefV1) -> Result<Vec<u8>, PayloadError> {
        reference.validate(self.project, reference.role)?;
        if reference.logical_length > self.budget.payload.bytes {
            return Err(PayloadError::Budget("object bytes"));
        }
        let objects = add(self.usage.unique_objects, 1)?;
        if objects > self.budget.max_objects {
            return Err(PayloadError::Budget("aggregate objects"));
        }
        let bytes = add(self.usage.logical_bytes, reference.logical_length)?;
        if bytes > self.budget.max_logical_bytes {
            return Err(PayloadError::Budget("aggregate logical bytes"));
        }
        // Reserve declared input work before source allocation. Lexical tokens
        // are added before hashing/field parsing once the original bytes arrive.
        if add(self.usage.work, reference.logical_length)? > self.budget.max_work {
            return Err(PayloadError::Budget("aggregate work"));
        }
        self.usage.unique_objects = objects;
        self.usage.logical_bytes = bytes;
        let bytes = self
            .source
            .read_exact(reference, reference.logical_length)?;
        if bytes.len() as u64 > reference.logical_length {
            return Err(PayloadError::Identity);
        }
        // The lexical scanner must see the aggregate remainder, not scan a
        // whole object under its larger per-object allowance before rejecting.
        let remaining_work = self
            .budget
            .max_work
            .checked_sub(self.usage.work)
            .ok_or(PayloadError::Overflow)?;
        let lexical_limits = PayloadCodecLimitsV1 {
            work: self.budget.payload.work.min(remaining_work),
            ..self.budget.payload
        };
        let stats = bounded::lexical_preflight(&bytes, lexical_limits)?;
        self.work(stats.work)?;
        Ok(bytes)
    }
    fn load(&mut self, reference: &PayloadObjectRefV1) -> Result<Arc<Loaded>, PayloadError> {
        reference.validate(self.project, reference.role)?;
        if let Some(value) = self.cache.get(reference).cloned() {
            self.usage.cache_hits = add(self.usage.cache_hits, 1)?;
            return Ok(value);
        }
        if self.cache.len() as u64 >= self.budget.max_cache_objects {
            return Err(PayloadError::Budget("structural cache"));
        }
        let bytes = self.read(reference)?;
        let value = Arc::new(match reference.role {
            PayloadRoleV1::HistorySequenceNode => {
                Loaded::Node(decode_preflighted(&bytes, reference, self.budget.payload)?)
            }
            PayloadRoleV1::EntryWithOrigin => {
                Loaded::Entry(decode_preflighted(&bytes, reference, self.budget.payload)?)
            }
            _ => return Err(PayloadError::Invalid("unexpected structural family")),
        });
        self.cache.insert(reference.clone(), value.clone());
        Ok(value)
    }
    fn context(&mut self, reference: &PublicationContextRef) {
        let object = reference.object();
        if self.seen_strong.insert((
            false,
            object.project,
            object.blob,
            object.schema_version,
            object.logical_length,
        )) {
            self.unresolved.publication_contexts.push(reference.clone());
        }
    }
    fn entry(
        &mut self,
        reference: &EntryWithOriginRefV1,
        output: &mut Vec<StructuralEntryFactV1>,
    ) -> Result<(), PayloadError> {
        self.work(1)?;
        self.usage.entry_occurrences = add(self.usage.entry_occurrences, 1)?;
        if self.usage.entry_occurrences > MAX_ACTIVE_ENTRIES {
            return Err(PayloadError::Budget("active entry occurrences"));
        }
        reference.validate(self.project)?;
        require(
            self.seen_entries.insert(reference.id()),
            "duplicate immutable active entry",
        )?;
        let loaded = self.load(reference.object())?;
        let Loaded::Entry(entry) = loaded.as_ref() else {
            return Err(PayloadError::Invalid("entry family"));
        };
        let effect = entry.effect.object();
        if self.seen_strong.insert((
            true,
            effect.project,
            effect.blob,
            effect.schema_version,
            effect.logical_length,
        )) {
            self.unresolved.effects.push(entry.effect.clone());
        }
        self.context(&entry.publication_context);
        // Legacy evidence deliberately is NOT enumerated as a strong root.
        output.push(StructuralEntryFactV1 {
            reference: reference.clone(),
            change_set_id: entry.change_set_id,
        });
        Ok(())
    }
    fn node(
        &mut self,
        reference: &HistorySequenceNodeRefV1,
        depth: u16,
        output: &mut Vec<StructuralEntryFactV1>,
    ) -> Result<(u64, u16), PayloadError> {
        self.work(1)?;
        if depth > self.budget.max_depth {
            return Err(PayloadError::Budget("structural depth"));
        }
        self.usage.node_occurrences = add(self.usage.node_occurrences, 1)?;
        if self.usage.node_occurrences > self.max_nodes {
            return Err(PayloadError::Budget("logical node occurrences"));
        }
        reference.validate(self.project)?;
        require(
            self.ancestry.insert(reference.object().clone()),
            "sequence cycle",
        )?;
        let value = self.load(reference.object())?;
        let Loaded::Node(node) = value.as_ref() else {
            return Err(PayloadError::Invalid("node family"));
        };
        let actual = match &node.node {
            SequenceNodeBodyV1::Leaf { entry } => {
                self.entry(entry, output)?;
                (1, 1)
            }
            SequenceNodeBodyV1::Branch { left, right } => {
                let next_depth = depth.checked_add(1).ok_or(PayloadError::Overflow)?;
                let (lc, lh) = self.node(left, next_depth, output)?;
                let (rc, rh) = self.node(right, next_depth, output)?;
                require(lh.abs_diff(rh) <= 1, "sequence AVL imbalance")?;
                (
                    add(lc, rc)?,
                    lh.max(rh).checked_add(1).ok_or(PayloadError::Overflow)?,
                )
            }
        };
        require(
            actual.0 == node.declared_count && actual.1 == node.declared_height,
            "recomputed node count/height",
        )?;
        self.ancestry.remove(reference.object());
        Ok(actual)
    }
    fn head(
        &mut self,
        head: &SequenceHeadV1,
        output: &mut Vec<StructuralEntryFactV1>,
    ) -> Result<(), PayloadError> {
        let count = match &head.node {
            Some(root) => self.node(root, 1, output)?.0,
            None => 0,
        };
        require(count == head.declared_count, "recomputed head count")
    }
}
/// One explicitly O(nodes + logical entry occurrences) cold traversal with
/// separately bounded bytes/fields/hash work. Standard hash membership is
/// amortized linear, not a wall-time bound. No edit/admission output exists.
pub fn verify_sequence_structure<S: ExactPayloadSourceV1>(
    expected_project: ProjectId,
    expected_root: &HistorySequenceRootRefV1,
    expected_heads: &ExpectedSequenceHeadsV1,
    source: &mut S,
    budget: StructureResolveBudgetV1,
) -> Result<VerifiedSequenceStructureV1, StructureError> {
    budget.validate()?;
    expected_root.validate(expected_project)?;
    expected_heads.undo.validate(expected_project)?;
    expected_heads.redo.validate(expected_project)?;
    let count = add(
        expected_heads.undo.declared_count,
        expected_heads.redo.declared_count,
    )?;
    require(
        count <= MAX_ACTIVE_ENTRIES,
        "combined expected active entries",
    )?;
    let stacks = u64::from(expected_heads.undo.node.is_some())
        + u64::from(expected_heads.redo.node.is_some());
    let max_nodes = (2 * MAX_ACTIVE_ENTRIES)
        .checked_sub(stacks)
        .ok_or(PayloadError::Overflow)?;
    let mut resolver = Resolver {
        project: expected_project,
        source,
        budget,
        usage: StructuralUsageV1::default(),
        cache: HashMap::new(),
        ancestry: HashSet::new(),
        seen_entries: HashSet::new(),
        unresolved: UnresolvedStrongRootsV1::default(),
        seen_strong: HashSet::new(),
        max_nodes,
    };
    let bytes = resolver.read(expected_root.object())?;
    let root: HistorySequenceRootV1 =
        decode_preflighted(&bytes, expected_root.object(), budget.payload)?;
    require(
        root.undo == expected_heads.undo && root.redo == expected_heads.redo,
        "exact expected heads/root binding",
    )?;
    resolver.context(&root.publication_context);
    let mut undo_entries = Vec::new();
    let mut redo_entries = Vec::new();
    resolver.head(&root.undo, &mut undo_entries)?;
    resolver.head(&root.redo, &mut redo_entries)?;
    let actual = resolver.usage.entry_occurrences;
    require(actual == count, "actual combined entries")?;
    let nodes = actual
        .checked_mul(2)
        .and_then(|value| value.checked_sub(stacks))
        .ok_or(PayloadError::Overflow)?;
    require(
        resolver.usage.node_occurrences == nodes,
        "full binary node occurrence bound",
    )?;
    // Every valid active occurrence has distinct entries and therefore distinct
    // nonempty subtrees; include the exact root envelope in object accounting.
    require(
        resolver.usage.unique_objects == add(add(nodes, actual)?, 1)?,
        "structural object bound",
    )?;
    Ok(VerifiedSequenceStructureV1 {
        expected_project,
        root: expected_root.clone(),
        heads: expected_heads.clone(),
        undo_entries,
        redo_entries,
        usage: resolver.usage,
        unresolved: resolver.unresolved,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    struct NoRead;
    impl ExactPayloadSourceV1 for NoRead {
        fn read_exact(&mut self, _: &PayloadObjectRefV1, _: u64) -> Result<Vec<u8>, PayloadError> {
            panic!("cycle ancestry must reject before another source read")
        }
    }
    #[test]
    fn ancestry_guard_rejects_a_cycle_without_trusting_cached_counts() {
        // Unit-test the structural guard independently of byte identity. A raw
        // self-referential object cannot bypass original-byte digest checks.
        let project = SequenceIdGenerator::new(9_500_000).generate();
        let reference = HistorySequenceNodeRefV1::new(PayloadObjectRefV1 {
            role: PayloadRoleV1::HistorySequenceNode,
            schema_version: 1,
            project,
            blob: BlobId::for_bytes(b"cycle guard fixture"),
            logical_length: 20,
        })
        .unwrap();
        let mut source = NoRead;
        let mut resolver = Resolver {
            project,
            source: &mut source,
            budget: StructureResolveBudgetV1::default(),
            usage: StructuralUsageV1::default(),
            cache: HashMap::new(),
            ancestry: HashSet::from([reference.object().clone()]),
            seen_entries: HashSet::new(),
            unresolved: UnresolvedStrongRootsV1::default(),
            seen_strong: HashSet::new(),
            max_nodes: 1999,
        };
        assert!(matches!(
            resolver.node(&reference, 1, &mut Vec::new()),
            Err(PayloadError::Invalid("sequence cycle"))
        ));
        assert_eq!(resolver.usage.node_occurrences, 1);
    }
}
