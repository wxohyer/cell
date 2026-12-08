//! 蓝图作者 DTO 的原生内存分配计量访问器（`Native` 序列化器与紧凑字节统计）。

use super::*;

pub(super) struct CompactCount(u64);
impl std::io::Write for CompactCount {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0 = self
            .0
            .checked_add(bytes.len() as u64)
            .ok_or_else(|| std::io::Error::other("compact byte count overflow"))?;
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
pub(in super::super) fn compact_count<T: ?Sized + Serialize>(value: &T) -> Result<u64, ProjectCommandError> {
    let mut count = CompactCount(0);
    serde_json::to_writer(&mut count, value).map_err(|e| invalid(e.to_string()))?;
    #[cfg(test)]
    record_json_output_work(count.0);
    Ok(count.0)
}
#[cfg(test)]
std::thread_local! { static NODE_RECORD_REFRESHES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }
pub(in super::super) fn compact_node_bytes(
    node: &NodeData,
) -> Result<std::num::NonZeroU32, ProjectCommandError> {
    #[cfg(test)]
    NODE_RECORD_REFRESHES.with(|count| count.set(count.get() + 1));
    let n = u32::try_from(compact_count(node)?)
        .ok()
        .and_then(std::num::NonZeroU32::new)
        .ok_or_else(|| {
            ProjectCommandError::new(
                ProjectErrorCode::BudgetExceeded,
                "node compact metric exceeds representable document bound",
            )
        })?;
    Ok(n)
}
// 通用 NodeData codec：字符串最多6L转义；已付native/schema形状的2L和
// 容器槽位乘3覆盖规范化字段、struct sequence/defaults与UUID规范文本。
// 这是计数访客的输出访问上界，不分配该大小的缓冲，也不是RSS。
pub(super) fn record_metric_work(native_shape: u64) -> Result<u64, ProjectCommandError> {
    native_shape
        .checked_mul(3)
        .ok_or_else(|| invalid("record metric work overflow"))
}
pub(super) const RECORD_SCALAR_SCRATCH: u64 = 2 * 20 + 32;
// 计数访客不构造JSON树；整数codec可能顺序格式化一个<=20B临时String。
// 未变字段复用所有记录的canonical统计，修改文本最多六倍JSON转义。
pub(super) fn cache_refresh_work(
    state: &Working,
    request: &SemanticActionRequest,
    wire: u64,
) -> Result<u64, ProjectCommandError> {
    if request.operation.as_str() == "blueprint.node_move" {
        return Ok(0);
    }
    let old = ref_key(&request.target)
        .and_then(|key| state.indexes().node_compact_bytes(key))
        .unwrap_or(0) as u64;
    sum(&[
        old,
        wire.checked_mul(6)
            .ok_or_else(|| invalid("record count work overflow"))?,
    ])
}

#[derive(Debug)]
pub(super) struct SizingError;
impl fmt::Display for SizingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Blueprint native size overflow")
    }
}
impl std::error::Error for SizingError {}
impl ser::Error for SizingError {
    fn custom<T: fmt::Display>(_: T) -> Self {
        Self
    }
}
pub(super) const AUTHOR_VALUE_VIEW: &str =
    "blueprint_definition::function_library::author_value_codec::Borrowed<'_>";
pub(super) fn inline_native<T: ?Sized>(value: &T) -> u64 {
    let inline = std::mem::size_of_val(value) as u64;
    if std::any::type_name::<T>().trim_start_matches('&') == AUTHOR_VALUE_VIEW {
        inline.max(std::mem::size_of::<AuthorValue>() as u64)
    } else {
        inline
    }
}
pub(super) struct Native {
    pub(super) bytes: u64,
    pub(super) empty_map_guard: bool,
}
impl Native {
    pub(super) fn add(&mut self, n: u64) -> Result<(), SizingError> {
        self.bytes = self.bytes.checked_add(n).ok_or(SizingError)?;
        Ok(())
    }
    pub(super) fn string(&mut self, n: usize) -> Result<(), SizingError> {
        self.add(
            (n as u64)
                .checked_mul(2)
                .and_then(|n| n.checked_add(32))
                .ok_or(SizingError)?,
        )
    }
}
#[derive(Clone, Copy)]
pub(super) enum Kind {
    Inline,
    Sequence,
    Map,
}
pub(super) struct Parts<'a> {
    native: &'a mut Native,
    kind: Kind,
    entries: u64,
    key: u64,
    width: u64,
}
impl Parts<'_> {
    fn element<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), SizingError> {
        if matches!(self.kind, Kind::Sequence) {
            self.native.add(
                inline_native(value)
                    .checked_mul(4)
                    .and_then(|n| n.checked_add(128))
                    .ok_or(SizingError)?,
            )?;
        }
        value.serialize(&mut *self.native)
    }
    fn finish(self) -> Result<(), SizingError> {
        if matches!(self.kind, Kind::Map) {
            // Rust 1.99 BTree B=6: 11 KV/12 children, minimum five KV in
            // non-root nodes. Empty mutable author maps may retain one leaf.
            let nodes = if self.entries == 0 {
                u64::from(self.native.empty_map_guard)
            } else {
                1 + (self.entries - 1) / 5
            };
            let width = if self.entries == 0 { 192 } else { self.width };
            self.native.add(
                nodes
                    .checked_mul(
                        width
                            .checked_mul(11)
                            .and_then(|n| n.checked_add(12 * size_of::<usize>() as u64 + 256))
                            .ok_or(SizingError)?,
                    )
                    .ok_or(SizingError)?,
            )?;
        }
        Ok(())
    }
}
impl<'a> ser::Serializer for &'a mut Native {
    type Ok = ();
    type Error = SizingError;
    type SerializeSeq = Parts<'a>;
    type SerializeTuple = Parts<'a>;
    type SerializeTupleStruct = Parts<'a>;
    type SerializeTupleVariant = Parts<'a>;
    type SerializeMap = Parts<'a>;
    type SerializeStruct = Parts<'a>;
    type SerializeStructVariant = Parts<'a>;
    fn serialize_bool(self, _: bool) -> Result<(), SizingError> {
        Ok(())
    }
    fn serialize_i8(self, _: i8) -> Result<(), SizingError> {
        Ok(())
    }
    fn serialize_i16(self, _: i16) -> Result<(), SizingError> {
        Ok(())
    }
    fn serialize_i32(self, _: i32) -> Result<(), SizingError> {
        Ok(())
    }
    fn serialize_i64(self, _: i64) -> Result<(), SizingError> {
        Ok(())
    }
    fn serialize_u8(self, _: u8) -> Result<(), SizingError> {
        Ok(())
    }
    fn serialize_u16(self, _: u16) -> Result<(), SizingError> {
        Ok(())
    }
    fn serialize_u32(self, _: u32) -> Result<(), SizingError> {
        Ok(())
    }
    fn serialize_u64(self, _: u64) -> Result<(), SizingError> {
        Ok(())
    }
    fn serialize_f32(self, _: f32) -> Result<(), SizingError> {
        Ok(())
    }
    fn serialize_f64(self, _: f64) -> Result<(), SizingError> {
        Ok(())
    }
    fn serialize_char(self, c: char) -> Result<(), SizingError> {
        self.string(c.len_utf8())
    }
    fn serialize_str(self, s: &str) -> Result<(), SizingError> {
        self.string(s.len())
    }
    fn serialize_bytes(self, s: &[u8]) -> Result<(), SizingError> {
        self.string(s.len())
    }
    fn serialize_none(self) -> Result<(), SizingError> {
        Ok(())
    }
    fn serialize_some<T: ?Sized + Serialize>(self, v: &T) -> Result<(), SizingError> {
        v.serialize(self)
    }
    fn serialize_unit(self) -> Result<(), SizingError> {
        Ok(())
    }
    fn serialize_unit_struct(self, _: &'static str) -> Result<(), SizingError> {
        Ok(())
    }
    fn serialize_unit_variant(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
    ) -> Result<(), SizingError> {
        Ok(())
    }
    fn serialize_newtype_struct<T: ?Sized + Serialize>(
        self,
        _: &'static str,
        v: &T,
    ) -> Result<(), SizingError> {
        v.serialize(self)
    }
    fn serialize_newtype_variant<T: ?Sized + Serialize>(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
        v: &T,
    ) -> Result<(), SizingError> {
        v.serialize(self)
    }
    fn serialize_seq(self, len: Option<usize>) -> Result<Parts<'a>, SizingError> {
        if len != Some(0) || self.empty_map_guard {
            self.add(512)?;
        }
        Ok(Parts {
            native: self,
            kind: Kind::Sequence,
            entries: 0,
            key: 0,
            width: 0,
        })
    }
    fn serialize_tuple(self, _: usize) -> Result<Parts<'a>, SizingError> {
        Ok(Parts {
            native: self,
            kind: Kind::Inline,
            entries: 0,
            key: 0,
            width: 0,
        })
    }
    fn serialize_tuple_struct(self, _: &'static str, n: usize) -> Result<Parts<'a>, SizingError> {
        self.serialize_tuple(n)
    }
    fn serialize_tuple_variant(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
        n: usize,
    ) -> Result<Parts<'a>, SizingError> {
        self.serialize_tuple(n)
    }
    fn serialize_map(self, _: Option<usize>) -> Result<Parts<'a>, SizingError> {
        Ok(Parts {
            native: self,
            kind: Kind::Map,
            entries: 0,
            key: 0,
            width: 0,
        })
    }
    fn serialize_struct(self, _: &'static str, n: usize) -> Result<Parts<'a>, SizingError> {
        self.serialize_tuple(n)
    }
    fn serialize_struct_variant(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
        n: usize,
    ) -> Result<Parts<'a>, SizingError> {
        self.serialize_tuple(n)
    }
    fn collect_str<T: ?Sized + fmt::Display>(self, value: &T) -> Result<(), SizingError> {
        struct Count(u64);
        impl fmt::Write for Count {
            fn write_str(&mut self, s: &str) -> fmt::Result {
                self.0 = self.0.checked_add(s.len() as u64).ok_or(fmt::Error)?;
                Ok(())
            }
        }
        let mut count = Count(0);
        fmt::write(&mut count, format_args!("{value}")).map_err(|_| SizingError)?;
        self.string(usize::try_from(count.0).map_err(|_| SizingError)?)
    }
}
impl SerializeSeq for Parts<'_> {
    type Ok = ();
    type Error = SizingError;
    fn serialize_element<T: ?Sized + Serialize>(&mut self, v: &T) -> Result<(), SizingError> {
        self.element(v)
    }
    fn end(self) -> Result<(), SizingError> {
        self.finish()
    }
}
impl SerializeTuple for Parts<'_> {
    type Ok = ();
    type Error = SizingError;
    fn serialize_element<T: ?Sized + Serialize>(&mut self, v: &T) -> Result<(), SizingError> {
        self.element(v)
    }
    fn end(self) -> Result<(), SizingError> {
        self.finish()
    }
}
impl SerializeTupleStruct for Parts<'_> {
    type Ok = ();
    type Error = SizingError;
    fn serialize_field<T: ?Sized + Serialize>(&mut self, v: &T) -> Result<(), SizingError> {
        self.element(v)
    }
    fn end(self) -> Result<(), SizingError> {
        self.finish()
    }
}
impl SerializeTupleVariant for Parts<'_> {
    type Ok = ();
    type Error = SizingError;
    fn serialize_field<T: ?Sized + Serialize>(&mut self, v: &T) -> Result<(), SizingError> {
        self.element(v)
    }
    fn end(self) -> Result<(), SizingError> {
        self.finish()
    }
}
impl SerializeStruct for Parts<'_> {
    type Ok = ();
    type Error = SizingError;
    fn serialize_field<T: ?Sized + Serialize>(
        &mut self,
        _: &'static str,
        v: &T,
    ) -> Result<(), SizingError> {
        self.element(v)
    }
    fn end(self) -> Result<(), SizingError> {
        self.finish()
    }
}
impl SerializeStructVariant for Parts<'_> {
    type Ok = ();
    type Error = SizingError;
    fn serialize_field<T: ?Sized + Serialize>(
        &mut self,
        _: &'static str,
        v: &T,
    ) -> Result<(), SizingError> {
        self.element(v)
    }
    fn end(self) -> Result<(), SizingError> {
        self.finish()
    }
}
impl SerializeMap for Parts<'_> {
    type Ok = ();
    type Error = SizingError;
    fn serialize_key<T: ?Sized + Serialize>(&mut self, k: &T) -> Result<(), SizingError> {
        self.key = inline_native(k);
        k.serialize(&mut *self.native)
    }
    fn serialize_value<T: ?Sized + Serialize>(&mut self, v: &T) -> Result<(), SizingError> {
        self.entries = self.entries.checked_add(1).ok_or(SizingError)?;
        self.width = self
            .width
            .max(self.key.checked_add(inline_native(v)).ok_or(SizingError)?);
        v.serialize(&mut *self.native)
    }
    fn end(self) -> Result<(), SizingError> {
        self.finish()
    }
}
/// Shared serializers measure the actual typed and owning-JSON layouts while
/// the schema source's original preparation callback has already prepaid the pass.
pub(crate) fn schema_allocation_shapes<T: ?Sized + Serialize>(
    value: &T,
) -> Result<(u64, u64), ProjectCommandError> {
    Ok((native(value, false)?, json_owning::measure(value)?.bytes))
}
pub(in super::super) fn native<T: ?Sized + Serialize>(
    value: &T,
    empty_map_guard: bool,
) -> Result<u64, ProjectCommandError> {
    let mut native = Native {
        bytes: inline_native(value) + 32,
        empty_map_guard,
    };
    value
        .serialize(&mut native)
        .map_err(|e| invalid(e.to_string()))?;
    Ok(native.bytes)
}
pub(in super::super) fn map<K, V>(count: usize) -> Result<u64, ProjectCommandError> {
    (count as u64)
        .checked_mul((size_of::<K>() + size_of::<V>() + 160) as u64)
        .ok_or_else(|| invalid("persistent index native bound overflow"))
}
pub(in super::super) fn caller_arc_shallow<T>() -> Result<u64, ProjectCommandError> {
    let bytes = std::mem::size_of::<T>()
        .checked_add(2 * std::mem::size_of::<std::sync::atomic::AtomicUsize>())
        .and_then(|n| n.checked_add(std::mem::align_of::<T>() - 1))
        .and_then(|n| n.checked_add(64))
        .ok_or_else(|| invalid("caller Arc shallow bound overflow"))?;
    Ok(bytes as u64)
}
pub(in super::super) fn members(live: usize, retired: usize) -> Result<u64, ProjectCommandError> {
    let slots = live
        .checked_add(retired)
        .ok_or_else(|| invalid("member count overflow"))?;
    map::<NodeId, super::ordered_members::Slot<NodeId, NodeImage>>(slots)
}
pub(in super::super) fn sum(values: &[u64]) -> Result<u64, ProjectCommandError> {
    values.iter().try_fold(0u64, |n, v| {
        n.checked_add(*v)
            .ok_or_else(|| invalid("native allocation bound overflow"))
    })
}

