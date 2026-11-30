//! 普通 Builtin UI 的 Reference 准入与完整准备费用；不另建作者模型。
use super::*;
use crate::layout_document::LayoutDocument;
#[cfg(test)]
use crate::owning_working::UiOwningWorking;
use std::io;
#[path = "current_open.rs"]
mod current_open;
#[path = "property_scope.rs"]
mod property_scope;
#[cfg(test)]
pub(super) fn property_cache_opening_fee(
    nodes: u64,
    body: u64,
) -> Result<cell_project::ProjectDomainTypedActionUpperBound, ProjectCommandError> {
    property_scope::opening_upper(nodes, body)
}
#[path = "source_shape_allocation.rs"]
mod source_shape_allocation;
use blueprint_definition::author_collections::PersistentAuthorMap;
#[cfg(test)]
#[path = "source_shape_allocation_tests.rs"]
mod source_shape_allocation_tests;
#[cfg(test)]
thread_local! {
    static SOURCE_SHAPE_PARSES: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

// 固定注册表元数据的源码闭集上界；独立 oracle 必须对当前 features 的全部
// Builtin、完整事件/属性合同及未过滤 affordances 核验。它不是作者规模限制。
// 独立完整默认/all-widgets 注册表探针已推翻旧 64 KiB（TextInput > 85 KiB）。
// 修正内部静态分项并真实预收；原 Hot/Cold/History 总池和动态作者预算不变。
// 完整闭集 oracle 持续检查此界，新增 Widget/Schema 越界须重新审阅而非裁剪行。
pub(crate) const MAX_BUILTIN_METADATA_BYTES: u64 = 128 * 1024;

fn unsupported() -> ProjectCommandError {
    ProjectCommandError::new(
        ProjectErrorCode::Unsupported,
        "reference UI requires the ordinary Builtin tree/text/name/visible profile",
    )
}
fn overflow() -> ProjectCommandError {
    ProjectCommandError::new(
        ProjectErrorCode::BudgetExceeded,
        "UI full preparation upper overflow",
    )
}

pub(crate) fn attribute_supported(key: &str) -> bool {
    !key.starts_with("bind")
        && (!key.starts_with("on") || key == "on-color")
        && !key.starts_with("command")
        && !key.starts_with("source")
        && !matches!(key, "src" | "resource" | "asset" | "url" | "file" | "path")
}
fn stylesheet_supported(source: &str) -> bool {
    let source = source.to_ascii_lowercase();
    !source.contains("url(") && !source.contains("@import")
}
pub(crate) fn node_supported(node: &crate::layout_document::UiLayoutNode) -> bool {
    node.resource_instance.is_none()
        && node.children.iter().all(|link| link.public_slot.is_none())
        && node.attributes.keys().all(|key| attribute_supported(key))
}
fn shell_supported(document: &LayoutDocument) -> bool {
    document.attachment.is_none()
        && document.public_slots.is_empty()
        && document.plot_curves.is_empty()
        && stylesheet_supported(&document.stylesheet)
}
pub(super) fn validate_profile(document: &LayoutDocument) -> Result<(), ProjectCommandError> {
    if shell_supported(document)
        && document.nodes.values().all(node_supported)
        && resource_relations::references(document).is_empty()
    {
        Ok(())
    } else {
        Err(unsupported())
    }
}

/// 冷开构造同次维护数字缓存；热准入不先遍历或物化全文。
#[derive(Clone)]
pub(crate) struct UiFullMetadata {
    shell_supported: bool,
    bad_nodes: usize,
    snapshot_bytes: u64,
    snapshot_rows: u64,
    static_schema_bytes: u64,
    style: StyleProjection,
    class_bytes: u64,
    class_items: u64,
    property_scopes: PersistentAuthorMap<crate::UiNodeId, property_scope::PropertyScope>,
    property_scope_native: u64,
}
impl UiFullMetadata {
    #[cfg(test)]
    pub(crate) fn new(
        document: &LayoutDocument,
        references: &[cell_project::ProjectDomainAssetReference],
        _: &SemanticSnapshot,
    ) -> Result<Self, ProjectCommandError> {
        Self::from_document(document, references)
    }
    pub(crate) fn from_document(
        document: &LayoutDocument,
        references: &[cell_project::ProjectDomainAssetReference],
    ) -> Result<Self, ProjectCommandError> {
        let static_schema_bytes = count_json(crate::discovery::schema_ref())?;
        let rows = document.nodes.len() + document.public_slots.len() + 1;
        let mut metadata = Self {
            shell_supported: shell_supported(document) && references.is_empty(),
            bad_nodes: 0,
            snapshot_rows: rows as u64,
            snapshot_bytes: 0,
            static_schema_bytes,
            style: stylesheet_projection(&document.stylesheet)?,
            class_bytes: 0,
            class_items: 0,
            property_scopes: property_scope::build(document)?,
            property_scope_native: 0,
        };
        for node in document.nodes.values() {
            let (bytes, items) = node_classes(node);
            metadata.class_bytes += bytes;
            metadata.class_items += items;
            metadata.bad_nodes += usize::from(!node_supported(node));
        }
        metadata.refresh_totals()?;
        Ok(metadata)
    }
    fn refresh_totals(&mut self) -> Result<(), ProjectCommandError> {
        let slot = PersistentAuthorMap::<crate::UiNodeId, property_scope::PropertyScope>::default()
            .insert_value_upper()
            .map_err(|_| overflow())?;
        self.property_scope_native = (self.property_scopes.len() as u64)
            .checked_mul(slot.retained_shallow_bytes)
            .ok_or_else(overflow)?;
        self.snapshot_bytes = self
            .snapshot_rows
            .checked_mul(MAX_BUILTIN_METADATA_BYTES)
            .ok_or_else(overflow)?;
        Ok(())
    }
    pub(crate) fn update_node(
        &mut self,
        before: Option<&crate::layout_document::UiLayoutNode>,
        after: Option<&crate::layout_document::UiLayoutNode>,
    ) -> Result<(), ProjectCommandError> {
        if let Some(node) = before {
            let (bytes, items) = node_classes(node);
            self.class_bytes -= bytes;
            self.class_items -= items;
            self.bad_nodes -= usize::from(!node_supported(node));
            self.snapshot_rows -= 1;
            if after.is_none() {
                self.property_scopes = self.property_scopes.removed(&node.id).0;
            }
        }
        if let Some(node) = after {
            let (bytes, items) = node_classes(node);
            self.class_bytes += bytes;
            self.class_items += items;
            self.bad_nodes += usize::from(!node_supported(node));
            self.snapshot_rows += 1;
            self.property_scopes = self
                .property_scopes
                .inserted(node.id, property_scope::PropertyScope::measure(node)?)
                .0;
        }
        self.refresh_totals()
    }
    pub(crate) fn scope_path_upper(
        &self,
        id: crate::UiNodeId,
    ) -> Result<
        blueprint_definition::author_collections::CollectionAllocationUpper,
        blueprint_definition::author_collections::CollectionError,
    > {
        self.property_scopes.replace_value_upper(&id)
    }
    pub(crate) fn local_fields_supported(&self, id: crate::UiNodeId) -> bool {
        self.property_scopes.get(&id).is_some_and(|s| s.local)
    }
    pub(crate) fn field_bytes(&self, id: crate::UiNodeId) -> Option<u64> {
        self.property_scopes.get(&id).map(|s| s.node_bytes)
    }
    pub(crate) fn changed_scopes_upper(
        &self,
        n: usize,
    ) -> Result<
        blueprint_definition::author_collections::CollectionAllocationUpper,
        ProjectCommandError,
    > {
        self.property_scopes
            .operations_upper(n, n, n)
            .map_err(|_| overflow())
    }
    pub(crate) fn replace_stylesheet(&mut self, css: &str) -> Result<(), ProjectCommandError> {
        self.style = stylesheet_projection(css)?;
        Ok(())
    }
    #[cfg(test)]
    pub(crate) fn authoring_diagnostic(&self) -> (u64, u64, u64, u64) {
        (
            self.snapshot_bytes,
            self.snapshot_rows,
            self.static_schema_bytes,
            self.style.retained,
        )
    }
    pub(crate) fn scope_native(&self) -> u64 {
        self.property_scope_native
    }
    pub(crate) fn note_attachment(
        &mut self,
        present: bool,
        references: bool,
        public_slots: bool,
        curves: bool,
        stylesheet: &str,
    ) {
        self.shell_supported =
            !present && !references && !public_slots && !curves && stylesheet_supported(stylesheet);
    }
    pub(crate) fn supported(&self) -> bool {
        self.shell_supported && self.bad_nodes == 0
    }
    pub(crate) fn preparation_metrics(
        &self,
        canonical_bytes: u64,
    ) -> Option<cell_project::ProjectDomainPreparationMetrics> {
        // 只有流式预检能在 decode 前证明的 Builtin profile 可以参与新 escrow 结算。
        // 宽 typed 根仍维护同一已有 snapshot 数字供独立 typed A 使用，但不授予
        // 新 root-open/Full 费用信用；其原作者能力及受控路径保持。
        if !self.supported() {
            return None;
        }
        let retained_bytes = canonical_bytes
            .checked_mul(6)?
            .checked_add(self.snapshot_rows.checked_mul(1024)?)?
            .checked_add(self.property_scope_native)?
            .checked_add(4096)?;
        let (style_work_units, style_staged_bytes, _) = self
            .style
            .usage(self.snapshot_rows, self.class_bytes, self.class_items)
            .ok()?;
        Some(cell_project::ProjectDomainPreparationMetrics {
            canonical_bytes,
            snapshot_bytes: self
                .snapshot_bytes
                .checked_add(canonical_bytes.checked_mul(16)?)?,
            snapshot_rows: self.snapshot_rows,
            retained_bytes,
            static_schema_bytes: self.static_schema_bytes,
            style_projection_bytes: self.style.retained,
            style_work_units,
            style_staged_bytes,
        })
    }
}
fn node_classes(node: &crate::layout_document::UiLayoutNode) -> (u64, u64) {
    node.attributes.get("class").map_or((0, 0), |raw| {
        (
            raw.len() as u64,
            raw.split_ascii_whitespace().count() as u64,
        )
    })
}

/// 调用方必须先通过原预算 sink 预扣输入扫描费用。此过程不构造 JSON AST。
pub(super) struct UiRootSourceShape {
    pub nodes: u64,
    /// 与 UiFullMetadata::supported 在合法当前 wire 上严格一致。
    /// false 仅表示本片不证明其 root-open escrow，不改变宽 typed 作者资格。
    #[cfg(test)]
    pub builtin_profile: bool,
    #[cfg(test)]
    pub style: StyleProjection,
    #[cfg(test)]
    pub class_bytes: u64,
    #[cfg(test)]
    pub class_items: u64,
}
pub(super) fn count_source_shape(bytes: &[u8]) -> Result<UiRootSourceShape, ProjectCommandError> {
    source_shape_allocation::scan(bytes)?;
    count_source_shape_prechecked(bytes)
}

fn count_source_shape_prechecked(bytes: &[u8]) -> Result<UiRootSourceShape, ProjectCommandError> {
    use serde::de::{self, DeserializeSeed, IgnoredAny, MapAccess, SeqAccess, Visitor};
    // 结构位置的string原本必拒；保持serde裁决和接受集合，只不再Debug复制作者正文。
    macro_rules! reject_structural_string {
        () => {
            fn visit_str<E: de::Error>(self, _: &str) -> Result<Self::Value, E> {
                Err(de::Error::custom(
                    "invalid string in UI structural position",
                ))
            }
        };
    }
    #[derive(Clone, Copy)]
    struct Scan {
        class_bytes: u64,
        class_items: u64,
        builtin: bool,
    }
    impl Default for Scan {
        fn default() -> Self {
            Self {
                class_bytes: 0,
                class_items: 0,
                builtin: true,
            }
        }
    }
    impl Scan {
        fn merge<E: de::Error>(&mut self, other: Self) -> Result<(), E> {
            self.class_bytes = self
                .class_bytes
                .checked_add(other.class_bytes)
                .ok_or_else(|| E::custom("class byte overflow"))?;
            self.class_items = self
                .class_items
                .checked_add(other.class_items)
                .ok_or_else(|| E::custom("class item overflow"))?;
            self.builtin &= other.builtin;
            Ok(())
        }
    }
    struct Nodes;
    impl<'de> Visitor<'de> for Nodes {
        type Value = (u64, Scan);
        reject_structural_string!();
        fn expecting(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            out.write_str("the UI node sequence")
        }
        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let (mut count, mut scan) = (0u64, Scan::default());
            while let Some(node) = seq.next_element_seed(Node)? {
                count += 1;
                if count > 10_000 {
                    return Err(de::Error::custom("UI node budget exceeded"));
                }
                scan.merge(node)?;
            }
            if count == 0 {
                return Err(de::Error::custom("UI nodes must not be empty"));
            }
            Ok((count, scan))
        }
    }
    impl<'de> DeserializeSeed<'de> for Nodes {
        type Value = (u64, Scan);
        fn deserialize<D: serde::Deserializer<'de>>(self, de: D) -> Result<Self::Value, D::Error> {
            de.deserialize_any(self)
        }
    }
    struct Class;
    impl<'de> Visitor<'de> for Class {
        type Value = Scan;
        fn expecting(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            out.write_str("a class string")
        }
        fn visit_str<E: de::Error>(self, raw: &str) -> Result<Scan, E> {
            Ok(Scan {
                class_bytes: raw.len() as u64,
                class_items: raw.split_ascii_whitespace().count() as u64,
                builtin: true,
            })
        }
    }
    impl<'de> DeserializeSeed<'de> for Class {
        type Value = Scan;
        fn deserialize<D: serde::Deserializer<'de>>(self, de: D) -> Result<Scan, D::Error> {
            de.deserialize_str(self)
        }
    }
    struct Attributes;
    impl<'de> Visitor<'de> for Attributes {
        type Value = Scan;
        reject_structural_string!();
        fn expecting(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            out.write_str("the UI attributes object")
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Scan, A::Error> {
            let mut scan = Scan::default();
            while let Some(key) = map.next_key::<String>()? {
                scan.builtin &= attribute_supported(&key);
                if key == "class" {
                    scan.merge(map.next_value_seed(Class)?)?;
                } else {
                    map.next_value::<IgnoredAny>()?;
                }
            }
            Ok(scan)
        }
    }
    impl<'de> DeserializeSeed<'de> for Attributes {
        type Value = Scan;
        fn deserialize<D: serde::Deserializer<'de>>(self, de: D) -> Result<Scan, D::Error> {
            de.deserialize_any(self)
        }
    }
    struct Content;
    impl<'de> Visitor<'de> for Content {
        type Value = Scan;
        reject_structural_string!();
        fn expecting(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            out.write_str("the UI content object")
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Scan, A::Error> {
            let mut scan = Scan::default();
            let mut kind = None;
            while let Some(key) = map.next_key::<String>()? {
                match key.as_str() {
                    "kind" => kind = Some(map.next_value::<String>()?),
                    "attributes" => scan.merge(map.next_value_seed(Attributes)?)?,
                    _ => {
                        map.next_value::<IgnoredAny>()?;
                    }
                }
            }
            scan.builtin &= kind.as_deref() == Some("builtin");
            Ok(scan)
        }
    }
    impl<'de> DeserializeSeed<'de> for Content {
        type Value = Scan;
        fn deserialize<D: serde::Deserializer<'de>>(self, de: D) -> Result<Scan, D::Error> {
            de.deserialize_any(self)
        }
    }
    struct Link;
    impl<'de> Visitor<'de> for Link {
        type Value = bool;
        reject_structural_string!();
        fn expecting(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            out.write_str("a UI child link")
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<bool, A::Error> {
            let mut builtin = true;
            while let Some(key) = map.next_key::<String>()? {
                if key == "public_slot" {
                    builtin &= map.next_value::<Option<IgnoredAny>>()?.is_none();
                } else {
                    map.next_value::<IgnoredAny>()?;
                }
            }
            Ok(builtin)
        }
    }
    impl<'de> DeserializeSeed<'de> for Link {
        type Value = bool;
        fn deserialize<D: serde::Deserializer<'de>>(self, de: D) -> Result<bool, D::Error> {
            de.deserialize_any(self)
        }
    }
    struct Links;
    impl<'de> Visitor<'de> for Links {
        type Value = bool;
        reject_structural_string!();
        fn expecting(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            out.write_str("UI child links")
        }
        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<bool, A::Error> {
            let mut builtin = true;
            while let Some(link) = seq.next_element_seed(Link)? {
                builtin &= link;
            }
            Ok(builtin)
        }
    }
    impl<'de> DeserializeSeed<'de> for Links {
        type Value = bool;
        fn deserialize<D: serde::Deserializer<'de>>(self, de: D) -> Result<bool, D::Error> {
            de.deserialize_any(self)
        }
    }
    struct Node;
    impl<'de> Visitor<'de> for Node {
        type Value = Scan;
        reject_structural_string!();
        fn expecting(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            out.write_str("the UI node object")
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Scan, A::Error> {
            let mut scan = Scan::default();
            let mut content = false;
            while let Some(key) = map.next_key::<String>()? {
                match key.as_str() {
                    "content" => {
                        scan.merge(map.next_value_seed(Content)?)?;
                        content = true;
                    }
                    "children" => scan.builtin &= map.next_value_seed(Links)?,
                    _ => {
                        map.next_value::<IgnoredAny>()?;
                    }
                }
            }
            scan.builtin &= content;
            Ok(scan)
        }
    }
    impl<'de> DeserializeSeed<'de> for Node {
        type Value = Scan;
        fn deserialize<D: serde::Deserializer<'de>>(self, de: D) -> Result<Scan, D::Error> {
            de.deserialize_any(self)
        }
    }
    struct Stylesheet;
    impl<'de> Visitor<'de> for Stylesheet {
        type Value = (StyleProjection, bool);
        fn expecting(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            out.write_str("the UI stylesheet string")
        }
        fn visit_str<E: de::Error>(self, source: &str) -> Result<Self::Value, E> {
            Ok((
                stylesheet_projection(source).map_err(de::Error::custom)?,
                stylesheet_supported(source),
            ))
        }
    }
    impl<'de> DeserializeSeed<'de> for Stylesheet {
        type Value = (StyleProjection, bool);
        fn deserialize<D: serde::Deserializer<'de>>(self, de: D) -> Result<Self::Value, D::Error> {
            de.deserialize_str(self)
        }
    }
    // 只判断当前宽字段是否为空；所有内容继续由原 parser 有界跳过，既不复制也不
    // 计算附件语言的语义行数。非空宽字段走既有受控路径，不授予本片的新结算信用。
    struct Empty;
    impl<'de> Visitor<'de> for Empty {
        type Value = bool;
        reject_structural_string!();
        fn expecting(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            out.write_str("an empty UI extension collection")
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<bool, A::Error> {
            let mut empty = true;
            while map.next_key::<IgnoredAny>()?.is_some() {
                empty = false;
                map.next_value::<IgnoredAny>()?;
            }
            Ok(empty)
        }
        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<bool, A::Error> {
            let mut empty = true;
            while seq.next_element::<IgnoredAny>()?.is_some() {
                empty = false;
            }
            Ok(empty)
        }
    }
    impl<'de> DeserializeSeed<'de> for Empty {
        type Value = bool;
        fn deserialize<D: serde::Deserializer<'de>>(self, de: D) -> Result<bool, D::Error> {
            de.deserialize_any(self)
        }
    }
    struct Document;
    impl<'de> Visitor<'de> for Document {
        type Value = UiRootSourceShape;
        reject_structural_string!();
        fn expecting(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            out.write_str("the current UI document object")
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<UiRootSourceShape, A::Error> {
            let mut seen = 0u16;
            let mut count = None;
            let mut style = StyleProjection::default();
            let mut builtin = true;
            while let Some(key) = map.next_key::<String>()? {
                let bit = match key.as_str() {
                    "schema_id" => 0,
                    "schema_version" => 1,
                    "title" => 2,
                    "root" => 3,
                    "nodes" => 4,
                    "stylesheet" => 5,
                    "attachment" => 6,
                    "public_slots" => 7,
                    "plot_curves" => 8,
                    _ => return Err(de::Error::custom("unknown UI document field")),
                };
                if seen & (1 << bit) != 0 {
                    return Err(de::Error::custom("duplicate UI document field"));
                }
                seen |= 1 << bit;
                match bit {
                    4 => count = Some(map.next_value_seed(Nodes)?),
                    5 => {
                        let (projection, allowed) = map.next_value_seed(Stylesheet)?;
                        style = projection;
                        builtin &= allowed;
                    }
                    6 => builtin &= map.next_value::<Option<IgnoredAny>>()?.is_none(),
                    7 | 8 => builtin &= map.next_value_seed(Empty)?,
                    _ => {
                        map.next_value::<IgnoredAny>()?;
                    }
                }
            }
            let (nodes, scan) = count.ok_or_else(|| de::Error::custom("UI nodes are missing"))?;
            #[cfg(not(test))]
            let _ = (
                builtin,
                scan.builtin,
                scan.class_bytes,
                scan.class_items,
                style,
            );
            Ok(UiRootSourceShape {
                nodes,
                #[cfg(test)]
                builtin_profile: builtin && scan.builtin,
                #[cfg(test)]
                style,
                #[cfg(test)]
                class_bytes: scan.class_bytes,
                #[cfg(test)]
                class_items: scan.class_items,
            })
        }
    }
    #[cfg(test)]
    SOURCE_SHAPE_PARSES.with(|count| count.set(count.get().saturating_add(1)));
    let mut decoder = serde_json::Deserializer::from_slice(bytes);
    let count =
        serde::de::Deserializer::deserialize_any(&mut decoder, Document).map_err(adapter_error)?;
    decoder.end().map_err(adapter_error)?;
    Ok(count)
}

#[derive(Clone, Copy, Default)]
pub(super) struct StyleProjection {
    pub retained: u64,
}
impl StyleProjection {
    fn usage(
        self,
        nodes: u64,
        class_bytes: u64,
        class_items: u64,
    ) -> Result<(u64, u64, u64), ProjectCommandError> {
        if self.retained == 0 {
            return Ok((0, 0, 0));
        }
        let complexity = nodes
            .checked_add(1)
            .and_then(|n| n.checked_add(class_bytes))
            .ok_or_else(overflow)?;
        let work = self.retained.checked_mul(complexity).ok_or_else(overflow)?;
        // work 与 stage 使用同一个受控保守投影，但与长期保留量分轴。
        let scratch = class_items.checked_mul(32).ok_or_else(overflow)?;
        Ok((work, work, scratch))
    }
}

/// 匹配 EUI strip_comments 的非嵌套注释规则与朴素 {..} block 边界。
/// 不解析 CSS AST；计入 selector 列表逐项 clone declarations 的真实扩张。
pub(super) fn stylesheet_projection(source: &str) -> Result<StyleProjection, ProjectCommandError> {
    let bytes = source.as_bytes();
    let (
        mut cursor,
        mut inside,
        mut selectors,
        mut selector_bytes,
        mut declaration_bytes,
        mut declaration_items,
    ) = (0usize, false, 1u64, 0u64, 0u64, 1u64);
    let mut total = 0u64;
    while cursor < bytes.len() {
        if bytes[cursor..].starts_with(b"/*") {
            cursor += 2;
            while cursor + 1 < bytes.len() && !bytes[cursor..].starts_with(b"*/") {
                cursor += 1;
            }
            if cursor + 1 >= bytes.len() {
                return Err(invalid("unterminated CSS comment"));
            }
            cursor += 2;
            continue;
        }
        let byte = bytes[cursor];
        cursor += 1;
        if inside {
            if byte == b'}' {
                let expanded = selectors
                    .checked_mul(declaration_bytes)
                    .ok_or_else(overflow)?
                    .checked_add(selector_bytes)
                    .ok_or_else(overflow)?
                    .checked_mul(128)
                    .ok_or_else(overflow)?
                    .checked_add(
                        selectors
                            .checked_mul(declaration_items.checked_add(1).ok_or_else(overflow)?)
                            .ok_or_else(overflow)?
                            .checked_mul(512)
                            .ok_or_else(overflow)?,
                    )
                    .ok_or_else(overflow)?;
                total = total.checked_add(expanded).ok_or_else(overflow)?;
                (
                    inside,
                    selectors,
                    selector_bytes,
                    declaration_bytes,
                    declaration_items,
                ) = (false, 1, 0, 0, 1);
            } else {
                declaration_bytes += 1;
                if byte == b';' {
                    declaration_items += 1;
                }
            }
        } else if byte == b'{' {
            inside = true;
        } else {
            selector_bytes += 1;
            if byte == b',' {
                selectors += 1;
            }
        }
    }
    if inside {
        return Err(invalid("CSS block is incomplete"));
    }
    Ok(StyleProjection { retained: total })
}

pub(super) fn prepaid_source_shape(
    bytes: &[u8],
    budget: &mut dyn cell_project::ProjectDomainPreparationBudget,
) -> Result<UiRootSourceShape, ProjectCommandError> {
    let body = bytes.len() as u64;
    let add = |a: u64, b: u64| a.checked_add(b).ok_or_else(overflow);
    let mul = |a: u64, b: u64| a.checked_mul(b).ok_or_else(overflow);
    let shape = if source_shape_allocation::PRECISE {
        let fixed = source_shape_allocation::diagnostic_bytes();
        // 词法pass也可能报固定错误，先付全文work及完整错误元数据再扫描。
        budget.reserve(add(mul(body, 8)?, 256)?, fixed, fixed)?;
        let allocation = source_shape_allocation::scan(bytes)?.allocation()?;
        budget.reserve(allocation.work, allocation.bytes, allocation.bytes)?;
        count_source_shape_prechecked(bytes)?
    } else {
        // 未享fast64分配证明的平台保持原全文费用和原Some opening escrow，
        // 不以None绕过first-open准入，也不改变作者能力或解析语义。
        budget.reserve(
            add(mul(body, 8)?, 256)?,
            add(mul(body, 4)?, 256)?,
            add(mul(body, 4)?, 256)?,
        )?;
        count_source_shape(bytes)?
    };
    // This new cached local closure is constructed by every owning opener,
    // including the legacy wide-profile path. Pay its real separate Work /
    // Stage / Resident before returning None; no Full eligibility is granted.
    let scope_cache = property_scope::opening_upper(shape.nodes, body)?;
    budget.reserve(
        scope_cache.work_units,
        scope_cache.staged_bytes,
        scope_cache.resident_bytes,
    )?;
    Ok(shape)
}
#[cfg(test)]
pub(super) fn working_open_upper(
    bytes: &[u8],
    budget: &mut dyn cell_project::ProjectDomainPreparationBudget,
) -> Result<Option<cell_project::ProjectDomainWorkingStateOpenUpperBound>, ProjectCommandError> {
    working_open_upper_in(bytes, budget, None)
}
pub(super) fn working_open_upper_in(
    bytes: &[u8],
    budget: &mut dyn cell_project::ProjectDomainPreparationBudget,
    environment: Option<&blueprint_editor::BlueprintDefinitionEnvironment>,
) -> Result<Option<cell_project::ProjectDomainWorkingStateOpenUpperBound>, ProjectCommandError> {
    let shape = prepaid_source_shape(bytes, budget)?;
    current_open::quote(bytes, shape.nodes, budget, environment, None).map(Some)
}
pub(super) fn working_full_open_upper_in(
    bytes: &[u8],
    budget: &mut dyn cell_project::ProjectDomainPreparationBudget,
    environment: &blueprint_editor::BlueprintDefinitionEnvironment,
    kind: cell_project::ProjectDomainFullImageOpenKind,
) -> Result<cell_project::ProjectDomainWorkingStateOpenUpperBound, ProjectCommandError> {
    let shape = prepaid_source_shape(bytes, budget)?;
    current_open::quote(bytes, shape.nodes, budget, Some(environment), Some(kind))
}
fn count_json(value: &impl Serialize) -> Result<u64, ProjectCommandError> {
    let mut counter = CountingWriter(0);
    serde_json::to_writer(&mut counter, value).map_err(adapter_error)?;
    Ok(counter.0)
}

struct CountingWriter(u64);
impl io::Write for CountingWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0 = self
            .0
            .checked_add(bytes.len() as u64)
            .ok_or_else(|| io::Error::other("UI snapshot count overflow"))?;
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
