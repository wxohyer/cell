//! 普通已接受事件的计数承诺。没有Serialize/对象身份，也不启用deferred队列。
//! 原history/result事实已编码；这里组合四Index与StateRoot/WalFrame的未来费用。
use super::super::{Index, QuotaSet, WalKind, retained_reservation};
use super::*;

#[derive(Clone, Debug)]
pub(crate) struct RegularWalShape {
    pub(crate) kind: WalKind,
    pub(crate) has_entry: bool,
    pub(crate) has_previous: bool,
}

/// 闭合 DTO 的保守额度形状。保留基于紧凑 JSON 得出的尺寸上界；
/// binary 的固定信封、字段编号、紧凑真实 ID 与整数均在该上界以内。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct JsonShapeBounds {
    pub(crate) encoded_bytes: u64,
    pub(crate) native_string_bytes: u64,
    pub(crate) native_items: u64,
    pub(crate) lexical_items: u64,
    pub(crate) depth: u16,
    pub(crate) max_string_bytes: u64,
}
fn budget_error(message: &str) -> crate::ProjectCommandError {
    crate::reference_format::budget(message)
}
fn add(a: u64, b: u64) -> Result<u64> {
    a.checked_add(b)
        .ok_or_else(|| budget("projection commitment addition overflow"))
}
fn mul(a: u64, b: u64) -> Result<u64> {
    a.checked_mul(b)
        .ok_or_else(|| budget("projection commitment multiplication overflow"))
}
fn len(value: usize) -> Result<u64> {
    u64::try_from(value).map_err(|_| budget("projection commitment usize overflow"))
}
fn sum(values: impl IntoIterator<Item = u64>) -> Result<u64> {
    values.into_iter().try_fold(0, add)
}
fn scalar(bytes: u64) -> JsonShapeBounds {
    JsonShapeBounds {
        encoded_bytes: bytes,
        native_items: 1,
        lexical_items: 1,
        ..Default::default()
    }
}
fn string(native_bytes: u64, escaped_bytes: u64) -> Result<JsonShapeBounds> {
    Ok(JsonShapeBounds {
        encoded_bytes: add(2, escaped_bytes)?,
        native_string_bytes: native_bytes,
        native_items: 1,
        lexical_items: 1,
        depth: 0,
        max_string_bytes: escaped_bytes,
    })
}
fn ascii(value: &str) -> Result<JsonShapeBounds> {
    require(
        value
            .bytes()
            .all(|b| (0x20..0x7f).contains(&b) && b != b'"' && b != b'\\'),
        "closed shape ASCII literal",
    )?;
    let bytes = len(value.len())?;
    string(bytes, bytes)
}
fn typed_id<T: cell_id::TypedCellId>() -> Result<JsonShapeBounds> {
    let prefix = ascii(T::PREFIX)?;
    // typed.rs PREFIX:CellId；CellId Display是36字节hyphenated UUID。
    let bytes = add(prefix.native_string_bytes, 1 + 36)?;
    string(bytes, bytes)
}
fn blob() -> Result<JsonShapeBounds> {
    string(5 + 64, 5 + 64)
}
fn object(fields: &[(&str, JsonShapeBounds)]) -> Result<JsonShapeBounds> {
    let count = len(fields.len())?;
    let mut out = JsonShapeBounds {
        encoded_bytes: add(2, count.saturating_sub(1))?,
        native_items: 1,
        lexical_items: add(2, count.saturating_sub(1))?,
        depth: 1,
        ..Default::default()
    };
    for (key, value) in fields {
        let key = ascii(key)?;
        out.encoded_bytes = sum([out.encoded_bytes, key.encoded_bytes, 1, value.encoded_bytes])?;
        out.native_string_bytes = sum([
            out.native_string_bytes,
            key.native_string_bytes,
            value.native_string_bytes,
        ])?;
        out.native_items = sum([out.native_items, 1, value.native_items])?;
        // lexical scanner对key、冒号、value分别计item；逗号与双括号单列。
        out.lexical_items = sum([out.lexical_items, 2, value.lexical_items])?;
        out.depth = out.depth.max(
            value
                .depth
                .checked_add(1)
                .ok_or_else(|| budget("shape depth overflow"))?,
        );
        out.max_string_bytes = out
            .max_string_bytes
            .max(key.max_string_bytes)
            .max(value.max_string_bytes);
    }
    Ok(out)
}
fn array_repeat(item: JsonShapeBounds, count: u64) -> Result<JsonShapeBounds> {
    let punctuation = add(2, count.saturating_sub(1))?;
    Ok(JsonShapeBounds {
        encoded_bytes: add(punctuation, mul(count, item.encoded_bytes)?)?,
        native_string_bytes: mul(count, item.native_string_bytes)?,
        native_items: add(1, mul(count, item.native_items)?)?,
        lexical_items: add(punctuation, mul(count, item.lexical_items)?)?,
        depth: if count == 0 {
            1
        } else {
            item.depth
                .checked_add(1)
                .ok_or_else(|| budget("shape depth overflow"))?
        },
        max_string_bytes: if count == 0 { 0 } else { item.max_string_bytes },
    })
}
fn array_pair(a: JsonShapeBounds, b: JsonShapeBounds) -> Result<JsonShapeBounds> {
    Ok(JsonShapeBounds {
        encoded_bytes: sum([3, a.encoded_bytes, b.encoded_bytes])?,
        native_string_bytes: add(a.native_string_bytes, b.native_string_bytes)?,
        native_items: sum([1, a.native_items, b.native_items])?,
        lexical_items: sum([3, a.lexical_items, b.lexical_items])?,
        depth: a
            .depth
            .max(b.depth)
            .checked_add(1)
            .ok_or_else(|| budget("shape depth overflow"))?,
        max_string_bytes: a.max_string_bytes.max(b.max_string_bytes),
    })
}
fn reference(role: &str) -> Result<JsonShapeBounds> {
    object(&[
        ("role", ascii(role)?),
        ("version", scalar(10)),
        ("project", typed_id::<ProjectId>()?),
        ("digest", blob()?),
        ("length", scalar(20)),
    ])
}
fn envelope(role: &str, payload: JsonShapeBounds) -> Result<JsonShapeBounds> {
    object(&[
        ("role", ascii(role)?),
        ("version", scalar(10)),
        ("project", typed_id::<ProjectId>()?),
        ("payload", payload),
    ])
}
fn cursor() -> Result<JsonShapeBounds> {
    object(&[
        ("session", typed_id::<crate::ProjectEditSessionId>()?),
        ("seq", scalar(20)),
    ])
}
fn index_root(nonempty: bool) -> Result<JsonShapeBounds> {
    object(&[
        (
            "tree",
            if nonempty {
                reference("index_node")?
            } else {
                scalar(4)
            },
        ),
        ("count", scalar(20)),
    ])
}
fn state_shape(indexes: [&Index; 4]) -> Result<JsonShapeBounds> {
    envelope(
        "state_root",
        object(&[
            ("selected_resource_catalog", reference("catalog")?),
            ("archive", reference("resource_archive")?),
            ("selected_archive", reference("resource_archive")?),
            ("folders", reference("folders")?),
            ("selected_folders", reference("folders")?),
            ("selected_settings", reference("settings")?),
            ("expired_result_snapshots_through", scalar(20)),
            ("author", index_root(indexes[0].len() > 0)?),
            ("saved", index_root(indexes[1].len() > 0)?),
            ("images", index_root(indexes[2].len() > 0)?),
            ("results", index_root(indexes[3].len() > 0)?),
            ("history", reference("history_root")?),
            ("catalog", reference("catalog")?),
            ("settings", reference("settings")?),
            ("cursor", cursor()?),
            ("saved_through", cursor()?),
        ])?,
    )
}
fn frame_shape(shape: &RegularWalShape, new_objects: u64) -> Result<JsonShapeBounds> {
    let kind = match shape.kind {
        WalKind::Execute => "execute",
        WalKind::Undo => "undo",
        WalKind::Redo => "redo",
        WalKind::ResultOnly => "result_only",
        WalKind::Save => {
            return Err(invalid(
                "SaveCompletion is outside ordinary projection commitment",
            ));
        }
    };
    // publication_plan、published_commit与resource_archive是Role最长的16字节snake_case。
    // 仅长度上界，既不制造该角色对象，也不声称new_objects全是此角色。
    envelope(
        "wal_frame",
        object(&[
            ("save", scalar(4)),
            ("source", reference("state_root")?),
            (
                "entry",
                if shape.has_entry {
                    reference("history_entry")?
                } else {
                    scalar(4)
                },
            ),
            (
                "new_objects",
                array_repeat(reference("publication_plan")?, new_objects)?,
            ),
            ("epoch", typed_id::<crate::ProjectEditSessionId>()?),
            ("sequence", scalar(20)),
            (
                "previous",
                if shape.has_previous {
                    blob()?
                } else {
                    scalar(4)
                },
            ),
            ("command_id", typed_id::<crate::ProjectCommandId>()?),
            ("binding", blob()?),
            ("kind", ascii(kind)?),
            ("from", cursor()?),
            ("to", cursor()?),
            ("state", reference("state_root")?),
            ("terminal", reference("terminal_result")?),
        ])?,
    )
}
fn largest_index_shape() -> Result<JsonShapeBounds> {
    let key = string(256, 6 * 256)?;
    let leaf = envelope(
        "index_node",
        object(&[
            ("kind", ascii("leaf")?),
            (
                "entries",
                array_repeat(array_pair(key, reference("publication_plan")?)?, 16)?,
            ),
        ])?,
    )?;
    let branch = envelope(
        "index_node",
        object(&[
            ("kind", ascii("branch")?),
            ("left", reference("index_node")?),
            ("right", reference("index_node")?),
            ("split_key", key),
            ("min_key", key),
            ("max_key", key),
            ("count", scalar(20)),
            ("height", scalar(10)),
        ])?,
    )?;
    leaf.check_profile()?;
    branch.check_profile()?;
    // 当前leaf同时覆盖branch各轴；字段变动时不可只保byte最大而漏其他profile。
    require(
        leaf.encoded_bytes >= branch.encoded_bytes
            && leaf.native_string_bytes >= branch.native_string_bytes
            && leaf.native_items >= branch.native_items
            && leaf.lexical_items >= branch.lexical_items
            && leaf.depth >= branch.depth
            && leaf.max_string_bytes >= branch.max_string_bytes,
        "index maximum shape axes",
    )?;
    Ok(leaf)
}
impl JsonShapeBounds {
    fn check_profile(self) -> Result<()> {
        require(
            self.encoded_bytes <= CONTROL_BYTES
                && self.native_string_bytes <= CONTROL_BYTES
                && self.native_items <= 100_000
                && self.lexical_items <= 100_000
                && self.depth <= 32
                && self.max_string_bytes <= 4096,
            "closed projection JSON profile",
        )
    }
    fn codec_allowance(self) -> Result<BudgetAllowance> {
        self.check_profile()?;
        Ok(BudgetAllowance {
            // audit(S+N), count(B), buffer(B), ObjectBatch.put hash(B)。
            // 保留原 lexical(B+T) 余量，供同作业其余校验使用。
            work: sum([
                self.native_string_bytes,
                self.native_items,
                mul(4, self.encoded_bytes)?,
                self.lexical_items,
            ])?,
            stage: self.encoded_bytes,
            ..Default::default()
        })
    }
}

#[cfg(test)]
pub(crate) struct LockedProjectionBudgets {
    pub(crate) projection: Budget,
    pub(crate) publication: Budget,
}
#[derive(Clone, Debug)]
pub(crate) struct RegularEventProjectionCommitment {
    pub(crate) typed_ref_upper: u64,
    pub(crate) logical_upper: u64,
    #[cfg(test)]
    pub(crate) index_encoded_upper: u64,
    #[cfg(test)]
    pub(crate) state_shape: JsonShapeBounds,
    #[cfg(test)]
    pub(crate) frame_shape: JsonShapeBounds,
    pub(crate) codec: BudgetAllowance,
    /// 含codec、原单ref quota slice及原facts元数据merge；不含publication。
    #[cfg(test)]
    pub(crate) projection: BudgetAllowance,
    /// 本事件新增facts/roots/output缓冲政策；不是完整Session/外部quota根RSS。
    pub(crate) retained_peak_upper: u64,
}
impl RegularEventProjectionCommitment {
    pub(crate) fn measure(
        project: ProjectId,
        facts: &ObjectBatch,
        indexes: [&Index; 4],
        shape: RegularWalShape,
        budget: &mut Budget,
    ) -> Result<Self> {
        require(
            !matches!(shape.kind, WalKind::Save),
            "ordinary projection excludes SaveCompletion",
        )?;
        require(
            facts.refs.len() <= 511 && facts.objects.len() <= facts.refs.len(),
            "ordinary projection fact fanout",
        )?;
        // 先收费再遍历metadata。这里只测量承诺，不提前运行未来codec/投影。
        let meta_scan = sum([
            // owning map反查typed refs的最坏比较次数；与未来codec额度分开计费。
            mul(
                mul(len(facts.objects.len())?, len(facts.refs.len())?)?,
                std::mem::size_of::<BlobId>() as u64,
            )?,
            mul(
                len(facts.refs.len())?,
                std::mem::size_of::<ObjectRef>() as u64,
            )?,
            mul(
                len(facts.objects.len())?,
                std::mem::size_of::<(BlobId, Arc<[u8]>)>() as u64,
            )?,
            mul(
                len(facts.ledger_facts.len())?,
                std::mem::size_of::<(
                    super::super::history_ledger::Key,
                    super::super::history_ledger::Fact,
                )>() as u64,
            )?,
            mul(
                len(facts.index_nodes.len())?,
                std::mem::size_of::<(std::sync::Weak<super::super::index::Node>, ObjectRef)>()
                    as u64,
            )?,
            mul(
                len(facts.history_nodes.len())?,
                std::mem::size_of::<ObjectRef>() as u64,
            )?,
        ])?;
        budget.work(meta_scan)?;
        let mut fact_logical = 0;
        for ((role, digest), value) in &facts.refs {
            value.check(project, *role)?;
            require(
                value.digest == *digest && !matches!(role, Role::StateRoot | Role::WalFrame),
                "ordinary fact exact identity/role",
            )?;
            fact_logical = add(fact_logical, value.length)?;
            if let Some(bytes) = facts.objects.get(digest) {
                require(
                    bytes.len() as u64 == value.length,
                    "ordinary fact owning length",
                )?;
            }
        }
        for digest in facts.objects.keys() {
            require(
                facts.refs.values().any(|r| r.digest == *digest),
                "ordinary owning fact has no typed ref",
            )?;
        }
        let mut index_objects = 0;
        let mut index_encoded_upper = 0;
        let mut visits = 0;
        let mut roots = 0;
        for index in indexes {
            let bound = index.projection_bounds();
            index_objects = add(index_objects, bound.object_refs)?;
            index_encoded_upper = add(index_encoded_upper, bound.encoded_bytes)?;
            visits = add(visits, bound.node_visits)?;
            roots = add(roots, index.retained_root_bytes())?;
        }
        let typed_ref_upper = sum([len(facts.refs.len())?, index_objects, 2])?;
        if typed_ref_upper > 513 {
            return Err(budget_error("ordinary projection frame ref fanout"));
        }
        let state_shape = state_shape(indexes)?;
        let frame_shape = frame_shape(&shape, typed_ref_upper - 1)?;
        let index_max = largest_index_shape()?;
        // 仅当前closed Index DTO：每native string出现在紧凑JSON中且转义不缩短，S<=B；
        // struct/map/seq/scalar/collect_str的每item有独立wire字节，N<=B（Some/newtype不加item）；
        // lexical每item至少消费1byte，T<=B。因此S+N+4B+T<=7B。
        // 不是任意Serialize定理；shape最大28265B同时低于100000 items门。
        require(
            index_max.encoded_bytes <= 100_000,
            "index byte-derived item bound",
        )?;
        let index_codec = BudgetAllowance {
            visits,
            work: mul(7, index_encoded_upper)?,
            stage: index_encoded_upper,
            ..Default::default()
        };
        let mut codec = index_codec
            .checked_add(state_shape.codec_allowance()?)?
            .checked_add(frame_shape.codec_allowance()?)?;
        let generated_bytes = sum([
            index_encoded_upper,
            state_shape.encoded_bytes,
            frame_shape.encoded_bytes,
        ])?;
        let logical_upper = add(fact_logical, generated_bytes)?;
        if logical_upper > 64 << 20 {
            return Err(budget_error("ordinary projection logical cap"));
        }
        // 7B只覆盖原codec，不含R2b新交叉检查。明确加入每次put固定metadata
        // 及可能旧payload重hash、facts合并和封帧全库存hash；不借quota余量。
        let fact_bytes = facts
            .objects
            .values()
            .try_fold(0u64, |n, bytes| add(n, len(bytes.len())?))?;
        let generated_objects = add(index_objects, 2)?;
        let writer_checks = sum([
            mul(generated_objects, ObjectBatch::insertion_work_upper())?,
            generated_bytes,
            ObjectBatch::compatibility_work_upper(
                len(facts.refs.len())?,
                len(facts.objects.len())?,
                fact_bytes,
            )?,
            ObjectBatch::inventory_work_upper(typed_ref_upper, typed_ref_upper, logical_upper)?,
        ])?;
        codec.work = add(codec.work, writer_checks)?;
        let largest_object = state_shape
            .encoded_bytes
            .max(frame_shape.encoded_bytes)
            .max(if index_objects == 0 {
                0
            } else {
                index_max.encoded_bytes.min(index_encoded_upper)
            });
        let retained_peak_upper = retained_reservation::regular_projection_peak(
            facts,
            roots,
            index_objects,
            generated_bytes,
            largest_object,
            typed_ref_upper,
        )?;
        if retained_peak_upper > 64 << 20 {
            return Err(budget_error("ordinary projection retained peak cap"));
        }
        QuotaSet::validate_maintenance_slice()?;
        let legacy_copy = sum([
            mul(len(facts.objects.len())?, 256)?,
            mul(len(facts.refs.len())?, 256)?,
            mul(len(facts.ledger_facts.len())?, 128)?,
        ])?;
        // 原worker固定收费不包含所有Vec；承诺至少覆盖实际保留metadata模型，
        // 不能由refs数量推断index/history登记Vec容量也被同样限制。
        let copy =
            legacy_copy.max(retained_reservation::batch_retained_weight(facts)?.metadata_bytes);
        let metadata = BudgetAllowance {
            visits: mul(typed_ref_upper, MAINTENANCE_SLICE_VISITS)?,
            work: add(mul(typed_ref_upper, MAINTENANCE_SLICE_WORK)?, copy)?,
            stage: add(mul(typed_ref_upper, MAINTENANCE_SLICE_STAGE)?, copy)?,
            resident: retained_peak_upper,
            ..Default::default()
        };
        #[cfg(not(test))]
        let _ = metadata;
        Ok(Self {
            typed_ref_upper,
            logical_upper,
            #[cfg(test)]
            index_encoded_upper,
            #[cfg(test)]
            state_shape,
            #[cfg(test)]
            frame_shape,
            codec,
            #[cfg(test)]
            projection: codec.checked_add(metadata)?,
            retained_peak_upper,
        })
    }
    #[cfg(test)]
    pub(crate) fn allocate_from(
        &self,
        job: &mut Budget,
        control: &ControlReservation,
    ) -> Result<LockedProjectionBudgets> {
        let publication = control.allowance(self.logical_upper, self.typed_ref_upper)?;
        let (projection, publication) = job.take_pair(self.projection, publication)?;
        Ok(LockedProjectionBudgets {
            projection,
            publication,
        })
    }
}

#[cfg(test)]
#[path = "projection_commitment_tests.rs"]
mod tests;
