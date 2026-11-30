//! Physical locations for project-owned immutable objects.
//!
//! The index is a copy-on-write radix tree keyed by the original byte digest.
//! A generation reuses all untouched pages and segment paths from its source.
use super::{Budget, ObjectBatch, Result, Role, budget, invalid, io, require};
use cell_storage::{AsyncStorage, ByteRange, OperationContext, StorageScheme, VirtualPath};
use db::BlobId;
use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

const SEGMENT_TARGET: u64 = 8 << 20;
const SEGMENT_ENTRIES: usize = 4096;
const PAGE_ENTRIES: usize = 64;
const LOCATION_BYTES: usize = 81;
const PAGE_MAX: u64 = (7 + PAGE_ENTRIES * LOCATION_BYTES) as u64;
const DIGEST_NIBBLES: usize = 64;
const PAGE_MAGIC: &[u8; 4] = b"CPI1";
const SEGMENT_ID_DOMAIN: &[u8] = b"cell.project.segment.v1\0";
const PAGE_CACHE_LIMIT: usize = 64;
#[cfg(any(test, not(target_arch = "wasm32")))]
const REPACK_BODY_BYTES: u64 = 32 << 20;
const KEEP_OPAQUE: u8 = 1;
const KEEP_RESULT: u8 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Location {
    pub segment: BlobId,
    pub length: u64,
    offset: u64,
    retention_flags: u8,
}

impl Location {
    pub(super) fn is_opaque(self) -> bool {
        self.retention_flags & KEEP_OPAQUE != 0
    }
    pub(super) fn is_result_material(self) -> bool {
        self.retention_flags & KEEP_RESULT != 0
    }
    pub(super) fn end(self) -> u64 {
        // All locations were already constructed or decoded through validate.
        self.offset + self.length
    }

    fn validate(self) -> Result<()> {
        require(
            self.retention_flags & !(KEEP_OPAQUE | KEEP_RESULT) == 0
                && self.length != 0
                && self.length <= Role::RawBody.cap()
                && if self.length > SEGMENT_TARGET {
                    self.offset == 0
                } else {
                    self.offset
                        .checked_add(self.length)
                        .is_some_and(|end| end <= SEGMENT_TARGET)
                },
            "invalid packed object range",
        )
    }
}

pub(super) type Entries = BTreeMap<BlobId, Location>;

#[derive(Clone)]
enum Page {
    Leaf(Entries),
    Branch([Option<BlobId>; 16]),
}

fn digest(raw: &[u8]) -> BlobId {
    BlobId::from_bytes(raw.try_into().expect("fixed digest field"))
}

fn number(raw: &[u8]) -> u64 {
    u64::from_le_bytes(raw.try_into().expect("fixed integer field"))
}

fn nibble(key: BlobId, depth: usize) -> usize {
    let byte = key.as_bytes()[depth / 2];
    if depth % 2 == 0 {
        usize::from(byte >> 4)
    } else {
        usize::from(byte & 0xf)
    }
}

impl Page {
    fn encode(&self) -> Vec<u8> {
        let mut bytes = PAGE_MAGIC.to_vec();
        match self {
            Self::Leaf(entries) => {
                bytes.push(0);
                bytes.extend((entries.len() as u16).to_le_bytes());
                for (key, location) in entries {
                    bytes.extend(key.as_bytes());
                    bytes.extend(location.segment.as_bytes());
                    bytes.extend(location.offset.to_le_bytes());
                    bytes.extend(location.length.to_le_bytes());
                    bytes.push(location.retention_flags);
                }
            }
            Self::Branch(children) => {
                bytes.push(1);
                let mask = children
                    .iter()
                    .enumerate()
                    .fold(0u16, |mask, (slot, child)| {
                        mask | (u16::from(child.is_some()) << slot)
                    });
                bytes.extend(mask.to_le_bytes());
                for child in children.iter().flatten() {
                    bytes.extend(child.as_bytes());
                }
            }
        }
        bytes
    }

    fn decode(bytes: &[u8]) -> Result<Self> {
        require(
            bytes.len() >= 7 && bytes.starts_with(PAGE_MAGIC),
            "packed index header",
        )?;
        let count_or_mask = u16::from_le_bytes([bytes[5], bytes[6]]);
        let body = &bytes[7..];
        match bytes[4] {
            0 => {
                let count = usize::from(count_or_mask);
                require(
                    count > 0 && count <= PAGE_ENTRIES && body.len() == count * LOCATION_BYTES,
                    "packed index leaf size",
                )?;
                let mut entries = Entries::new();
                let mut previous = None;
                for entry in body.chunks_exact(LOCATION_BYTES) {
                    let key = digest(&entry[..32]);
                    require(
                        previous.is_none_or(|prior| prior < key),
                        "packed index key order",
                    )?;
                    let location = Location {
                        segment: digest(&entry[32..64]),
                        offset: number(&entry[64..72]),
                        length: number(&entry[72..80]),
                        retention_flags: entry[80],
                    };
                    location.validate()?;
                    entries.insert(key, location);
                    previous = Some(key);
                }
                Ok(Self::Leaf(entries))
            }
            1 => {
                require(
                    count_or_mask != 0 && body.len() == count_or_mask.count_ones() as usize * 32,
                    "packed index branch size",
                )?;
                let mut children = [None; 16];
                let mut digests = body.chunks_exact(32);
                for (slot, child) in children.iter_mut().enumerate() {
                    if count_or_mask & (1 << slot) != 0 {
                        *child = digests.next().map(digest);
                    }
                }
                Ok(Self::Branch(children))
            }
            _ => Err(invalid("packed index page kind")),
        }
    }

    fn validate_prefix(&self, key: BlobId, depth: usize) -> Result<()> {
        match self {
            Self::Branch(_) => require(depth < DIGEST_NIBBLES, "packed index branch depth"),
            Self::Leaf(entries) => {
                let same_prefix =
                    |entry: BlobId| (0..depth).all(|i| nibble(entry, i) == nibble(key, i));
                require(
                    entries
                        .first_key_value()
                        .is_some_and(|(first, _)| same_prefix(*first))
                        && entries
                            .last_key_value()
                            .is_some_and(|(last, _)| same_prefix(*last)),
                    "packed index leaf routed under wrong prefix",
                )
            }
        }
    }
}

fn physical_path(kind: &str, id: BlobId) -> Result<VirtualPath> {
    let hex = id.hex();
    VirtualPath::new(
        StorageScheme::Project,
        format!(".cell/{kind}/{}/{}", &hex[..2], hex),
    )
    .map_err(io)
}

pub(super) fn page_path(id: BlobId) -> Result<VirtualPath> {
    physical_path("pack-index", id)
}

pub(super) fn segment_path(id: BlobId) -> Result<VirtualPath> {
    physical_path("segments", id)
}

pub(super) fn plan_path(id: BlobId, creation: bool) -> Result<VirtualPath> {
    physical_path(
        if creation {
            "creation-plans"
        } else {
            "publish-plans"
        },
        id,
    )
}

pub(crate) fn collectible_path_digest(path: &VirtualPath) -> Option<BlobId> {
    let (kind, filename) = path.path().rsplit_once('/')?;
    let (kind, _) = kind.rsplit_once('/')?;
    let id: BlobId = format!("blob:{filename}").parse().ok()?;
    let canonical = match kind {
        ".cell/pack-index" => page_path(id).ok()?,
        ".cell/segments" => segment_path(id).ok()?,
        ".cell/publish-plans" => plan_path(id, false).ok()?,
        _ => return None,
    };
    (canonical == *path).then_some(id)
}

pub(super) struct Inventory {
    pub pages: BTreeSet<BlobId>,
    pub entries: Entries,
}

pub(super) async fn inventory<S: AsyncStorage>(
    storage: &S,
    root: BlobId,
    limit: usize,
    b: &mut Budget,
) -> Result<Inventory> {
    let cache = PageCache::default();
    let mut inventory = Inventory {
        pages: BTreeSet::new(),
        entries: BTreeMap::new(),
    };
    let mut stack = vec![(root, 0, [0u8; 32])];
    while let Some((id, depth, prefix)) = stack.pop() {
        b.visit()?;
        require(inventory.pages.len() < limit, "pack maintenance page bound")?;
        require(inventory.pages.insert(id), "repeated packed index page")?;
        let page = cache
            .page(storage, id, b, &OperationContext::default())
            .await?;
        page.validate_prefix(BlobId::from_bytes(prefix), depth)?;
        match &*page {
            Page::Leaf(entries) => {
                require(
                    inventory.entries.len() + entries.len() <= limit,
                    "pack maintenance object bound",
                )?;
                b.stage(entries.len() as u64 * 128)?;
                for (&key, &location) in entries {
                    require(
                        inventory.entries.insert(key, location).is_none(),
                        "duplicate maintenance object",
                    )?;
                }
            }
            Page::Branch(children) => {
                for (slot, &child) in children.iter().enumerate() {
                    if let Some(child) = child {
                        let mut prefix = prefix;
                        if depth % 2 == 0 {
                            prefix[depth / 2] |= (slot as u8) << 4;
                        } else {
                            prefix[depth / 2] |= slot as u8;
                        }
                        stack.push((child, depth + 1, prefix));
                    }
                }
            }
        }
    }
    Ok(inventory)
}

#[derive(Default)]
pub(super) struct PageCache {
    pages: std::sync::Mutex<BTreeMap<BlobId, Arc<Page>>>,
}

impl PageCache {
    async fn page<S: AsyncStorage>(
        &self,
        storage: &S,
        id: BlobId,
        b: &mut Budget,
        context: &OperationContext,
    ) -> Result<Arc<Page>> {
        context.check(0).map_err(io)?;
        if let Some(page) = self
            .pages
            .lock()
            .map_err(|_| invalid("packed index cache poisoned"))?
            .get(&id)
            .cloned()
        {
            return Ok(page);
        }
        // Each physical request has this hard byte ceiling, independently of
        // the object's logical byte limit. Charge in advance up to that maximum.
        b.io(PAGE_MAX)?;
        b.work(PAGE_MAX)?;
        let bytes = storage
            .read_async(&page_path(id)?, &context.clone().with_budget(PAGE_MAX))
            .await
            .map_err(io)?;
        require(
            bytes.len() as u64 <= PAGE_MAX && BlobId::for_bytes(&bytes) == id,
            "packed index page digest",
        )?;
        let page = Arc::new(Page::decode(&bytes)?);
        let mut cache = self
            .pages
            .lock()
            .map_err(|_| invalid("packed index cache poisoned"))?;
        if cache.len() == PAGE_CACHE_LIMIT {
            // Retain pages needed across hot adjacent keys without growing with
            // total project cardinality.
            cache.clear();
        }
        cache.insert(id, page.clone());
        Ok(page)
    }

    pub(super) async fn locate<S: AsyncStorage>(
        &self,
        storage: &S,
        root: BlobId,
        key: BlobId,
        b: &mut Budget,
    ) -> Result<Option<Location>> {
        self.locate_with_context(storage, root, key, b, &OperationContext::default())
            .await
    }

    pub(super) async fn locate_with_context<S: AsyncStorage>(
        &self,
        storage: &S,
        root: BlobId,
        key: BlobId,
        b: &mut Budget,
        context: &OperationContext,
    ) -> Result<Option<Location>> {
        let mut id = root;
        let mut depth = 0;
        loop {
            let page = self.page(storage, id, b, context).await?;
            page.validate_prefix(key, depth)?;
            match &*page {
                Page::Leaf(entries) => return Ok(entries.get(&key).copied()),
                Page::Branch(children) => {
                    let Some(child) = children[nibble(key, depth)] else {
                        return Ok(None);
                    };
                    id = child;
                    depth += 1;
                }
            }
        }
    }
}

pub(super) async fn read_record<S: AsyncStorage>(
    storage: &S,
    location: Location,
    key: BlobId,
    context: &OperationContext,
) -> Result<Vec<u8>> {
    location.validate()?;
    let bytes = storage
        .read_range_async(
            &segment_path(location.segment)?,
            ByteRange::new(location.offset, location.length),
            context,
        )
        .await
        .map_err(io)?;
    require(
        bytes.len() as u64 == location.length && BlobId::for_bytes(&bytes) == key,
        "packed object original byte identity",
    )?;
    Ok(bytes)
}

struct Segment {
    id: BlobId,
    members: Vec<Arc<[u8]>>,
    len: u64,
}

fn seal_segment(members: Vec<(BlobId, Arc<[u8]>, u8)>, entries: &mut Entries) -> Result<Segment> {
    let mut manifest = SEGMENT_ID_DOMAIN.to_vec();
    for (digest, bytes, _) in &members {
        manifest.extend(digest.as_bytes());
        manifest.extend((bytes.len() as u64).to_le_bytes());
    }
    let id = BlobId::for_bytes(&manifest);
    let mut offset = 0;
    let mut bodies = Vec::with_capacity(members.len());
    for (key, bytes, retention_flags) in members {
        let length = bytes.len() as u64;
        let location = Location {
            segment: id,
            length,
            offset,
            retention_flags,
        };
        location.validate()?;
        offset = offset
            .checked_add(length)
            .ok_or_else(|| budget("packed segment size"))?;
        entries.insert(key, location);
        bodies.push(bytes);
    }
    Ok(Segment {
        id,
        members: bodies,
        len: offset,
    })
}

pub(super) struct PreparedPack {
    pub root: BlobId,
    segments: Vec<Segment>,
    pages: BTreeMap<BlobId, Vec<u8>>,
    object_count: u64,
}

/// Stage extra immutable records in a disposable negative test fixture. The
/// test must explicitly select the returned root in its own candidate HEAD.
#[cfg(feature = "packed-object-test-support")]
#[doc(hidden)]
pub async fn stage_packed_records_for_test<S: AsyncStorage>(
    storage: &S,
    expected_head: &[u8],
    records: &BTreeMap<BlobId, Arc<[u8]>>,
) -> std::result::Result<BlobId, crate::ProjectCommandError> {
    use super::{Head, Phase, codec};
    require(
        !records.is_empty() && records.len() <= 4096,
        "packed fixture record count",
    )?;
    require(
        codec::head_bytes(storage).await?.as_deref() == Some(expected_head),
        "packed fixture source HEAD changed",
    )?;
    let mut allowance = Budget::cold();
    let head: Head = codec::decode(expected_head, Role::PublicationPlan, &mut allowance)?;
    head.validate()?;
    require(
        head.phase == Phase::Ready,
        "packed fixture source requires Ready HEAD",
    )?;
    let pack = PreparedPack::build(
        storage,
        head.pack_index,
        records,
        &BTreeMap::new(),
        &mut allowance,
    )
    .await?;
    pack.persist(storage, &mut allowance).await?;
    require(
        codec::head_bytes(storage).await?.as_deref() == Some(expected_head),
        "packed fixture source HEAD changed while staging",
    )?;
    Ok(pack.root)
}

impl PreparedPack {
    /// Rewrite the selected index from prevalidated live entries. Copy sparse
    /// segments within a fixed byte ceiling and preserve the other locations.
    #[cfg(any(test, not(target_arch = "wasm32")))]
    pub(super) async fn for_collection<S: AsyncStorage>(
        storage: &S,
        all: &Inventory,
        mut live: Entries,
        physical_lengths: &BTreeMap<BlobId, u64>,
        b: &mut Budget,
    ) -> Result<(Self, BTreeSet<BlobId>, BTreeSet<BlobId>)> {
        let mut live_sizes: BTreeMap<BlobId, u64> = BTreeMap::new();
        for location in live.values() {
            let total = live_sizes.entry(location.segment).or_default();
            *total = total
                .checked_add(location.length)
                .ok_or_else(|| budget("live segment lengths"))?;
        }
        let mut move_segments = BTreeSet::new();
        let mut remaining = REPACK_BODY_BYTES;
        for (&segment, &needed) in &live_sizes {
            let available = *physical_lengths
                .get(&segment)
                .ok_or_else(|| invalid("missing live pack segment"))?;
            if needed < available / 2 && needed <= remaining {
                move_segments.insert(segment);
                remaining -= needed;
            }
        }
        let mut moved = BTreeMap::new();
        for (&key, &location) in &live {
            if move_segments.contains(&location.segment) {
                b.io(location.length)?;
                b.work(location.length)?;
                b.stage(location.length)?;
                let bytes = read_record(
                    storage,
                    location,
                    key,
                    &OperationContext::default().with_budget(location.length),
                )
                .await?;
                moved.insert(key, (Arc::from(bytes), location.retention_flags));
            }
        }
        // Assemble the relocated records the same way as an ordinary append.
        let mut segments = Vec::new();
        let mut pending = Vec::new();
        let mut len = 0;
        let copied = moved.len() as u64;
        for (key, (bytes, retention_flags)) in moved {
            let bytes: Arc<[u8]> = bytes;
            let size = bytes.len() as u64;
            if !pending.is_empty()
                && (len + size > SEGMENT_TARGET || pending.len() == SEGMENT_ENTRIES)
            {
                segments.push(seal_segment(std::mem::take(&mut pending), &mut live)?);
                len = 0;
            }
            len += size;
            pending.push((key, bytes, retention_flags));
        }
        if !pending.is_empty() {
            segments.push(seal_segment(pending, &mut live)?);
        }
        let live_segments = live.values().map(|location| location.segment).collect();
        let cache = PageCache::default();
        let mut pages = BTreeMap::new();
        let root = merge_page(storage, &cache, None, 0, live, &mut pages, b).await?;
        let live_pages = pages.keys().copied().collect();
        pages.retain(|id, _| !all.pages.contains(id));
        Ok((
            Self {
                root,
                segments,
                pages,
                object_count: copied,
            },
            live_segments,
            live_pages,
        ))
    }

    pub(super) async fn for_publication<S: AsyncStorage>(
        storage: &S,
        previous_root: Option<BlobId>,
        objects: &ObjectBatch,
        b: &mut Budget,
    ) -> Result<Self> {
        let mut retained = BTreeMap::new();
        for &(role, digest) in objects.refs.keys() {
            let flags = match role {
                Role::RawBody => KEEP_OPAQUE,
                Role::Request | Role::Diff => KEEP_RESULT,
                _ => continue,
            };
            *retained.entry(digest).or_default() |= flags;
        }
        Self::build(storage, previous_root, &objects.objects, &retained, b).await
    }

    async fn build<S: AsyncStorage>(
        storage: &S,
        previous_root: Option<BlobId>,
        objects: &BTreeMap<BlobId, Arc<[u8]>>,
        retention_flags: &BTreeMap<BlobId, u8>,
        b: &mut Budget,
    ) -> Result<Self> {
        let cache = PageCache::default();
        let mut entries = Entries::new();
        let mut pending = Vec::new();
        let mut len: u64 = 0;
        let mut segments = Vec::new();
        let mut pages = BTreeMap::new();
        for (&key, bytes) in objects {
            let retention_flags = retention_flags.get(&key).copied().unwrap_or_default();
            let size = bytes.len() as u64;
            require(
                size > 0 && size <= Role::RawBody.cap(),
                "object size at pack admission",
            )?;
            b.work(192)?;
            b.stage(128)?;
            if let Some(root) = previous_root {
                if let Some(mut location) = cache.locate(storage, root, key, b).await? {
                    require(
                        location.length == size,
                        "reused packed object's logical length changed",
                    )?;
                    b.io(size)?;
                    b.work(size)?;
                    let stored = read_record(
                        storage,
                        location,
                        key,
                        &OperationContext::default().with_budget(size),
                    )
                    .await?;
                    require(stored == bytes.as_ref(), "reused packed object changed")?;
                    if retention_flags & !location.retention_flags != 0 {
                        location.retention_flags |= retention_flags;
                        entries.insert(key, location);
                    }
                    continue;
                }
            }
            b.work(size)?;
            require(
                BlobId::for_bytes(bytes) == key,
                "new packed object digest mismatch",
            )?;
            if !pending.is_empty()
                && (len + size > SEGMENT_TARGET || pending.len() == SEGMENT_ENTRIES)
            {
                segments.push(seal_segment(std::mem::take(&mut pending), &mut entries)?);
                len = 0;
            }
            len += size;
            pending.push((key, bytes.clone(), retention_flags));
        }
        if !pending.is_empty() {
            segments.push(seal_segment(pending, &mut entries)?);
        }
        let root = if entries.is_empty() {
            previous_root.ok_or_else(|| invalid("initial packed publication has no objects"))?
        } else {
            merge_page(storage, &cache, previous_root, 0, entries, &mut pages, b).await?
        };
        Ok(Self {
            root,
            segments,
            pages,
            object_count: objects.len() as u64,
        })
    }

    pub(super) fn persistence_cost(&self) -> Result<(u64, u64, u64)> {
        let bytes = self
            .segments
            .iter()
            .map(|segment| segment.len)
            .chain(self.pages.values().map(|page| page.len() as u64))
            .try_fold(0u64, |sum, size| {
                sum.checked_add(size).ok_or_else(|| budget("packed writes"))
            })?;
        let buffer = self
            .segments
            .iter()
            .filter(|segment| segment.members.len() > 1)
            .map(|segment| segment.len)
            .max()
            .unwrap_or_default();
        let passes = bytes
            .checked_mul(2)
            .ok_or_else(|| budget("packed write passes"))?;
        Ok((self.object_count, passes, buffer))
    }

    pub(super) async fn persist<S: AsyncStorage>(&self, storage: &S, b: &mut Budget) -> Result<()> {
        let (visits, passes, buffer) = self.persistence_cost()?;
        for _ in 0..visits {
            b.visit()?;
        }
        b.io(passes)?;
        b.work(passes)?;
        b.stage(buffer)?;
        let publisher =
            crate::publication::ProjectPublisher::new(crate::staging::BorrowedStorage(storage));
        let mut reused_buffer = Vec::with_capacity(buffer as usize);
        for segment in &self.segments {
            let contents = if segment.members.len() == 1 {
                &*segment.members[0]
            } else {
                reused_buffer.clear();
                for bytes in &segment.members {
                    reused_buffer.extend(bytes.as_ref());
                }
                reused_buffer.as_slice()
            };
            publisher
                .store_immutable_at(
                    segment_path(segment.id)?,
                    contents,
                    &OperationContext::default().with_budget(segment.len),
                )
                .await
                .map_err(io)?;
        }
        for (id, bytes) in &self.pages {
            publisher
                .store_immutable_at(
                    page_path(*id)?,
                    bytes,
                    &OperationContext::default().with_budget(bytes.len() as u64),
                )
                .await
                .map_err(io)?;
        }
        Ok(())
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;

fn merge_page<'a, S: AsyncStorage>(
    storage: &'a S,
    cache: &'a PageCache,
    previous: Option<BlobId>,
    depth: usize,
    mut entries: Entries,
    pages: &'a mut BTreeMap<BlobId, Vec<u8>>,
    b: &'a mut Budget,
) -> Pin<Box<dyn Future<Output = Result<BlobId>> + 'a>> {
    Box::pin(async move {
        let Some(&first) = entries.keys().next() else {
            return Err(invalid("empty packed index update"));
        };
        let mut children = [None; 16];
        let mut was_branch = false;
        if let Some(id) = previous {
            let page = cache
                .page(storage, id, b, &OperationContext::default())
                .await?;
            page.validate_prefix(first, depth)?;
            match &*page {
                Page::Leaf(previous) => {
                    for (&key, &location) in previous {
                        let current = entries.entry(key).or_insert(location);
                        let mut expected = location;
                        expected.retention_flags |= current.retention_flags;
                        require(
                            *current == expected,
                            "packed index points to a replacement object",
                        )?;
                    }
                }
                Page::Branch(previous) => {
                    was_branch = true;
                    children = *previous;
                }
            }
        }
        let page = if !was_branch && entries.len() <= PAGE_ENTRIES {
            Page::Leaf(entries)
        } else {
            require(
                depth < DIGEST_NIBBLES,
                "packed index capacity at digest depth",
            )?;
            let mut groups: [_; 16] = std::array::from_fn(|_| Entries::new());
            for (key, location) in entries {
                groups[nibble(key, depth)].insert(key, location);
            }
            for (child, group) in children.iter_mut().zip(groups) {
                if !group.is_empty() {
                    *child =
                        Some(merge_page(storage, cache, *child, depth + 1, group, pages, b).await?);
                }
            }
            Page::Branch(children)
        };
        let bytes = page.encode();
        b.stage(bytes.len() as u64)?;
        b.work(bytes.len() as u64 * 2)?;
        let id = BlobId::for_bytes(&bytes);
        pages.insert(id, bytes);
        Ok(id)
    })
}
