//! 同次retained验证的Stage投影；不决定文档合法性、不构造证明对象或缓存。
//! 只覆盖空CSS/空作者attrs、无资源的原生Label/定位与线性容器。其它合法
//! 文档返回None，继续原费用。真实验证仍先执行，原opening peak并未降低。
use crate::layout_document::LayoutBudget;
#[cfg(test)]
use crate::layout_document::{ChildLink, LayoutDocument, StoredSlot, UiLayoutNode};
#[cfg(test)]
use eui::declarative::SourceElementKey;
use eui::declarative::{StyleSource, UiElement, WidgetFactoryRegistry};
use std::mem::size_of;

fn text(len: usize) -> Option<u64> {
    (len as u64).checked_add(32)
}
fn vector<T>(cap: usize) -> Option<u64> {
    if cap == 0 {
        return Some(0);
    }
    let grows = u64::from(usize::BITS - cap.leading_zeros()) + 1;
    (cap as u64)
        .checked_mul(2)?
        .checked_mul(size_of::<T>() as u64)?
        .checked_add(grows.checked_mul(32)?)?
        .checked_add(size_of::<Vec<T>>() as u64)
}
fn tree<K, V>(len: usize) -> Option<u64> {
    if len == 0 {
        return Some(0);
    }
    // Rust 1.100.1 B=6，非root至少5KV；包含12条边/parent/len/alignment。
    let nodes = 1 + (len as u64 - 1) / 5;
    nodes.checked_mul(
        ((size_of::<K>() + size_of::<V>()) as u64)
            .checked_mul(11)?
            .checked_add(12 * size_of::<usize>() as u64 + 256)?,
    )
}
fn add(total: &mut u64, amount: u64) -> Option<()> {
    *total = total.checked_add(amount)?;
    Some(())
}

fn growth_capacity(len: usize) -> Option<usize> {
    if len == 0 {
        Some(0)
    } else {
        len.checked_next_power_of_two()
            .map(|capacity| capacity.max(4))
    }
}

/// 只计已经过原serde/typed校验的Slot实际JSON数字字段；不解析另一套JSON。
/// 完整named patterns使新增字段/variant必须重新闭合，None/Auto/bool/枚举无数字。
#[cfg(test)]
fn slot_number_fields(slot: StoredSlot) -> Option<u64> {
    use crate::layout_document::{
        StoredAnchorAxis, StoredDockSize, StoredItemLayout, StoredLength,
    };
    fn length(value: StoredLength) -> u64 {
        match value {
            StoredLength::Auto => 0,
            StoredLength::Pixels(_) | StoredLength::Percent(_) => 1,
        }
    }
    fn item(value: StoredItemLayout) -> Option<u64> {
        let StoredItemLayout {
            width,
            height,
            min,
            max,
            margin,
        } = value;
        length(width)
            .checked_add(length(height))?
            .checked_add(min.len() as u64)?
            .checked_add(margin.len() as u64)?
            .checked_add(max.iter().filter(|value| value.is_some()).count() as u64)
    }
    fn axis(value: StoredAnchorAxis) -> u64 {
        match value {
            StoredAnchorAxis::Point { at: _, offset: _ } => 2,
            StoredAnchorAxis::Stretch {
                min: _,
                max: _,
                start_inset: _,
                end_inset: _,
            } => 4,
        }
    }
    match slot {
        StoredSlot::Content {} => Some(0),
        StoredSlot::Overlay {
            item: value,
            horizontal: _,
            vertical: _,
        } => item(value),
        StoredSlot::Linear {
            item: value,
            grow: _,
            cross_align: _,
        } => item(value)?.checked_add(1),
        StoredSlot::Anchor {
            item: value,
            x,
            y,
            pivot,
        } => item(value)?
            .checked_add(axis(x))?
            .checked_add(axis(y))?
            .checked_add(pivot.len() as u64),
        // Grid row/column为短u16整数，本无Bigint；这里仍保守支付两个数字。
        StoredSlot::Grid {
            row: _,
            column: _,
            item: value,
            horizontal: _,
            vertical: _,
        } => item(value)?.checked_add(2),
        StoredSlot::Wrap { item: value } => item(value),
        StoredSlot::Canvas {
            x: _,
            y: _,
            width,
            height,
            z_index: _,
        } => length(width).checked_add(length(height))?.checked_add(3),
        StoredSlot::Dock {
            region: _,
            size,
            min_size: _,
            max_size,
            resizable: _,
            item: value,
            horizontal: _,
            vertical: _,
        } => {
            let size = match size {
                StoredDockSize::Pixels(_) | StoredDockSize::Fraction(_) => 1,
            };
            item(value)?
                .checked_add(size)?
                .checked_add(1)?
                .checked_add(u64::from(max_size.is_some()))
        }
    }
}

/// 从原validate_build已生成、尚未消耗的同一IR借用计量。每node递归一次，
/// 没有新Vec/String/树副本。typed Slot下放的真实String长度也包含在账内。
pub(super) fn ir_stage(root: &UiElement, registry: &WidgetFactoryRegistry) -> Option<u64> {
    fn visit(e: &UiElement, registry: &WidgetFactoryRegistry, depth: usize) -> Option<u64> {
        if depth > LayoutBudget::default().max_depth
            || !registry.is_builtin(&e.tag)
            || !matches!(
                e.tag.as_str(),
                "Label" | "OverlayPanel" | "AnchorPanel" | "HBox" | "VBox"
            )
        {
            return None;
        }
        let mut attrs = tree::<String, String>(e.attributes.len())?;
        let mut formatted = 0u64;
        for (key, value) in &e.attributes {
            if !matches!(key.as_str(), "id" | "text") && !key.starts_with("slot-") {
                return None;
            }
            add(
                &mut attrs,
                text(key.len())?.checked_add(text(value.len())?)?,
            )?;
            if key.starts_with("slot-") {
                // to_attributes的format! String创建时可能多次growth；clone只len。
                // 以现有IR真实capacity计其全部增长，不把最终len冒充累计allocation。
                add(&mut formatted, vector::<u8>(value.capacity())?)?;
            }
        }
        // sealed decode/build路径2lower：tag、attrs/text、children Vec各次新分配。
        let one = text(e.tag.len())?
            .checked_add(text(e.text.len())?)?
            .checked_add(attrs)?
            .checked_add(vector::<UiElement>(growth_capacity(e.children.len())?)?)?;
        let mut total = one.checked_mul(2)?;
        add(&mut total, formatted.checked_mul(2)?)?;
        // 1pure resolve +Builder child/root-preflight resolve +slot register resolve
        // 至多3份retain前attrs/tag；slot浅构造另1份。root没有slot也保守支付。
        add(
            &mut total,
            attrs.checked_add(text(e.tag.len())?)?.checked_mul(4)?,
        )?;
        let mut slots = 0usize;
        for (key, value) in &e.attributes {
            if !key.starts_with("slot-") {
                continue;
            }
            slots = slots.checked_add(1)?;
            // 每次resolve的override有Literal/resolve、properties/sources插入、
            // attrs替换/entry、source()clone和原XML来源重插；合计至多20份KV
            // String对（key和值分别收），三次resolve均付。无CSS/token分支。
            add(
                &mut total,
                text(key.len())?
                    .checked_add(text(value.len())?)?
                    .checked_mul(60)?,
            )?;
        }
        // 每resolve的style(properties+sources)+returned sources，三棵BTree。
        add(
            &mut total,
            tree::<String, String>(slots)?
                .checked_add(tree::<String, StyleSource>(slots)?.checked_mul(2)?)?
                .checked_mul(3)?,
        )?;
        add(
            &mut total,
            registry
                .descriptor_clone_allocation(&e.tag)?
                // tree node、pure layout、registration、parent resolve、slot
                // register至多5次；tree的每条入边另clone其parent描述，下面单列。
                .checked_mul(5)?,
        )?;
        for child in &e.children {
            add(&mut total, visit(child, registry, depth + 1)?)?;
        }
        Some(total)
    }
    visit(root, registry, 0)
}

/// 所有操作发生在原同步opening escrow内。1tree/source-key/pure-layout、
/// 2lower、1author-build；decode和两个canonical Vec不共享正文副本。
#[cfg(test)]
pub(super) fn stage(
    bytes: &[u8],
    doc: &LayoutDocument,
    registry: &WidgetFactoryRegistry,
    canonical: &Vec<u8>,
    previous: &Vec<u8>,
    ir: u64,
    initial_capacity: (usize, usize),
) -> Option<u64> {
    // 与serde_json锁定build.rs的fast_arithmetic64证明平台一致；其它平台旧费。
    let precise = cfg!(any(
        target_pointer_width = "64",
        target_arch = "aarch64",
        target_arch = "loongarch64",
        target_arch = "mips64",
        target_arch = "powerpc64",
        target_arch = "riscv64",
        target_arch = "wasm32",
        target_arch = "x86_64"
    ));
    if !precise
        || initial_capacity.0 != canonical.capacity()
        || initial_capacity.1 != previous.capacity()
        || bytes != canonical.as_slice()
        || !doc.stylesheet.is_empty()
        || doc.attachment.is_some()
        || !doc.public_slots.is_empty()
        || !doc.plot_curves.is_empty()
        || !doc.property_bindings.is_empty()
        || doc.nodes.values().any(|node| {
            !node.visible
                || !node.attributes.is_empty()
                || node.resource_instance.is_some()
                || !registry.is_builtin(&node.tag)
                || !matches!(
                    node.tag.as_str(),
                    "Label" | "OverlayPanel" | "AnchorPanel" | "HBox" | "VBox"
                )
        })
    {
        return None;
    }
    let n = doc.nodes.len();
    let mut total = registry.registration_allocation_usage()?.1;
    add(&mut total, ir)?;
    let (builder_fixed, builder_node) = eui::declarative::author_validation_builder_allocation();
    let (font_fixed, font_measure) = eui::author_validation_empty_font_allocation()?;
    add(&mut total, builder_fixed.checked_add(font_fixed)?)?;
    // serde wire nodes Vec先存在，再move到author BTree。字符串本身不重复clone。
    let node_cap = n.checked_next_power_of_two()?.max(4);
    add(
        &mut total,
        vector::<crate::layout_document::composition::ResourceNode>(node_cap)?,
    )?;
    add(&mut total, tree::<crate::UiNodeId, UiLayoutNode>(n)?)?;
    // id::deserialize_typed_id先String::deserialize再parse，临时不存入Doc。
    // canonical root1+node N+child E=N-1，共2N个UiNodeId字符串。
    let id_len = <crate::UiNodeId as cell_id::TypedCellId>::PREFIX
        .len()
        .checked_add(1 + 36)?;
    add(
        &mut total,
        (n as u64).checked_mul(2)?.checked_mul(text(id_len)?)?,
    )?;
    // serde_core1.0.229 Content最大payload为Vec/String，加enum tag/alignment；
    // 这个本地只读尺寸投影覆盖Native/wasm32，不引用serde私有API或构造Content。
    // NodeContent的内部tag过滤kind后3pair(cap4)，空attrs Map不分配。
    type ContentProjection = (Vec<usize>, u64);
    let content_node = vector::<(ContentProjection, ContentProjection)>(4)?;
    add(&mut total, (n as u64).checked_mul(content_node)?)?;
    add(
        &mut total,
        text(doc.schema_id.len())?.checked_add(text(doc.title.len())?)?,
    )?;
    // from_slice共享escaped scratch：所有growth累计<=4*rawMax+16。
    // canonical含escape时取完整input上界；普通UTF8字面字符串直接借用再to_owned。
    if bytes.contains(&b'\\') {
        add(
            &mut total,
            (bytes.len() as u64).checked_mul(4)?.checked_add(16 + 56)?,
        )?;
    }
    // 数字/small-string解码共享scratch的最小容量/头；大转义上面另计。
    add(&mut total, 256)?;
    // 每个实际wire数字仍保留完整float_roundtrip最坏两个Bigint，锁定fast64
    // 与SourceShape同一75limb证明。Auto/None没有numeric payload，不按32候选
    // 冒充已发生的数值解析；schema_version的canonical短u32不走Bigint。
    let edges = n.saturating_sub(1) as u64;
    // 最大的Anchor Slot内部tag临时buffer：root4pair、item5(cap8)、
    // width/height各2(cap4)、x/y原Map各5(cap8)、x/y过滤kind再各cap8。
    // min/max/margin和pivot共4个Seq(cap4)。Overlay/Linear只用其子集。
    // ContentDeserializer直接move既有Content，转义Content::String就是最终
    // author String，不再clone正文；from_slice scratch另按上面的4input支付。
    let pair4 = vector::<(ContentProjection, ContentProjection)>(4)?;
    let pair8 = vector::<(ContentProjection, ContentProjection)>(8)?;
    let content_edge = pair4
        .checked_mul(3)?
        .checked_add(pair8.checked_mul(5)?)?
        .checked_add(vector::<ContentProjection>(4)?.checked_mul(4)?)?;
    add(&mut total, edges.checked_mul(content_edge)?)?;
    let numbers = doc
        .nodes
        .values()
        .flat_map(|node| node.children.iter())
        .try_fold(0u64, |sum, link| {
            sum.checked_add(slot_number_fields(link.slot)?)
        })?;
    add(
        &mut total,
        numbers.checked_mul(2 * (20 + 40 + 80) * 8 + 6 * 32 + 2 * 24)?,
    )?;
    // 2lower的keys/sources/elements及pending/rendered/children增长；1结构校验
    // 的parents/names/visited以及1pure-layout的成功report，均按真实行数计。
    add(
        &mut total,
        tree::<crate::UiNodeId, SourceElementKey>(n)?.checked_mul(2)?,
    )?;
    add(
        &mut total,
        tree::<SourceElementKey, crate::UiNodeId>(n)?.checked_mul(2)?,
    )?;
    add(
        &mut total,
        tree::<crate::UiNodeId, UiElement>(n)?.checked_mul(2)?,
    )?;
    add(
        &mut total,
        tree::<crate::UiNodeId, crate::UiNodeId>(n)?.checked_mul(3)?,
    )?;
    add(
        &mut total,
        vector::<eui::declarative::ValidatedLayoutNode>(node_cap)?,
    )?;
    add(
        &mut total,
        vector::<crate::UiNodeId>(node_cap)?.checked_mul(4)?,
    )?;
    add(&mut total, vector::<(crate::UiNodeId, usize)>(node_cap)?)?;
    add(&mut total, vector::<(&UiElement, usize)>(node_cap)?)?;
    // builtin_ir_parts还持有根pending Vec和一份parts Vec；无resource闭集只有1part。
    add(&mut total, vector::<crate::UiNodeId>(4)?)?;
    add(
        &mut total,
        vector::<
            cell_ui_eui::lowering::LoweredUiDocument<cell_project::ProjectDomainAssetReference>,
        >(4)?,
    )?;
    // SourceKeys seen/reserved、purelayout ids、Builder的ids/source/style/slot表。
    // 各表桶数不超过nextPow2(2N+1)，所有growth累计<2B。私有payload
    // sizeof汇总由EUI模块提供，String/attrs/source拥有数据在下面单列。
    let buckets = n
        .checked_mul(2)?
        .checked_add(1)?
        .checked_next_power_of_two()? as u64;
    add(
        &mut total,
        buckets
            .checked_mul(2)?
            .checked_mul(builder_node.checked_add(8 * size_of::<usize>() as u64 + 8)?)?
            .checked_add(8 * 16 * 32)?,
    )?;
    let max_tag = doc.nodes.values().map(|node| node.tag.len()).max()?;
    let digits = n.max(1).ilog10() as u64 + 1;
    // 每条成功path至多min(N,128)个tag[index]段。一个validator的format增长
    // 与report path.clone都支付；按深度上界，不依赖节点ID或fixture形状。
    let path = (n.min(LayoutBudget::default().max_depth) as u64)
        .checked_mul(max_tag as u64 + digits + 3)?;
    add(
        &mut total,
        (n as u64).checked_mul(path.checked_mul(5)?.checked_add(128)?)?,
    )?;
    for node in doc.nodes.values() {
        // UiTree::validate_slot_parent每条edge复制parent的描述，不能拿child
        // 标签描述大小代替。原一个tree检查，每条真实edge分别支付。
        add(
            &mut total,
            registry
                .descriptor_clone_allocation(&node.tag)?
                .checked_mul(node.children.len() as u64)?,
        )?;
        let authored = text(node.tag.len())?
            .checked_add(text(node.name.len())?)?
            .checked_add(text(node.text.len())?)?;
        // freshDoc1；一个tree的浅element(tag/name/text)1；lower已在ir计。
        add(&mut total, authored.checked_mul(2)?)?;
        add(&mut total, vector::<ChildLink>(node.children.capacity())?)?;
        // 一次tree浅element id属性；IR的真实id/text/Slot在ir内单独覆盖。
        add(&mut total, tree::<String, String>(1)?)?;
        add(&mut total, text(2)?)?;
        // ids在1pure-layout HashSet和Builder各复制一次，theme binding复制tag。
        add(
            &mut total,
            text(node.name.len())?
                .checked_mul(2)?
                .checked_add(text(node.tag.len())?)?,
        )?;
        let widget = match node.tag.as_str() {
            "Label" => size_of::<eui::Label>(),
            "OverlayPanel" => size_of::<eui::OverlayPanel>(),
            "AnchorPanel" => size_of::<eui::AnchorPanel>(),
            "HBox" => size_of::<eui::layout::HBox>(),
            "VBox" => size_of::<eui::layout::VBox>(),
            _ => return None,
        };
        add(&mut total, widget as u64 + 32)?;
        // PositionedChild/linear children与slots表的inline上界，构造不布局。
        add(
            &mut total,
            vector::<(eui::WidgetRef, StoredSlot)>(growth_capacity(node.children.len())?)?,
        )?;
        if node.tag == "Label" {
            // element_text +format_text(text.clone)，无format属性；f64有限数字
            // 默认精度0/1最多312B，format String的累计growth另付，不按输入长度猜。
            add(
                &mut total,
                text(node.text.len())?
                    .checked_mul(2)?
                    .checked_add(4 * 312 + 16)?,
            )?;
            // 构造与父容器支持检查的测量次数保守按整树N+1；无字体早退每次2Arc。
            add(&mut total, font_measure.checked_mul(n as u64 + 1)?)?;
        }
    }
    // 本私有retained入口两Vec均预先分配。BoundedWriter只append，不clear/shrink/seek；
    // 上面真实initial==final才证明没有growth。其它Vec仍按通用累计2cap计。
    add(
        &mut total,
        (canonical.capacity() as u64)
            .checked_add(previous.capacity() as u64)?
            .checked_add(2 * (size_of::<Vec<u8>>() as u64 + 32))?,
    )?;
    Some(total)
}

#[cfg(test)]
mod allocation_tests {
    use super::*;
    use crate::layout_document::{
        StoredAlign, StoredAnchorAxis, StoredDockRegion, StoredDockSize, StoredItemLayout,
        StoredLength,
    };
    fn wire_numbers(value: &serde_json::Value) -> u64 {
        match value {
            serde_json::Value::Number(_) => 1,
            serde_json::Value::Array(values) => values.iter().map(wire_numbers).sum(),
            serde_json::Value::Object(values) => values.values().map(wire_numbers).sum(),
            _ => 0,
        }
    }
    #[test]
    fn typed_slot_numeric_projection_matches_all_current_wire_variants_and_optional_fields() {
        let item = StoredItemLayout::default();
        let full = StoredItemLayout {
            width: StoredLength::Pixels(12.5),
            height: StoredLength::Percent(0.5),
            max: [Some(30.), Some(60.)],
            ..item
        };
        let slots = [
            StoredSlot::Content {},
            StoredSlot::Wrap { item },
            StoredSlot::Overlay {
                item,
                horizontal: StoredAlign::Start,
                vertical: StoredAlign::Start,
            },
            StoredSlot::Overlay {
                item: full,
                horizontal: StoredAlign::Center,
                vertical: StoredAlign::End,
            },
            StoredSlot::Linear {
                item,
                grow: 2.,
                cross_align: StoredAlign::Start,
            },
            StoredSlot::Anchor {
                item: full,
                x: StoredAnchorAxis::Point {
                    at: 0.5,
                    offset: 2.,
                },
                y: StoredAnchorAxis::Stretch {
                    min: 0.,
                    max: 1.,
                    start_inset: 2.,
                    end_inset: 3.,
                },
                pivot: [0.5, 0.5],
            },
            StoredSlot::Grid {
                row: 17,
                column: 29,
                item,
                horizontal: StoredAlign::Start,
                vertical: StoredAlign::Start,
            },
            StoredSlot::Dock {
                region: StoredDockRegion::Left,
                size: StoredDockSize::Pixels(12.),
                min_size: 0.,
                max_size: None,
                resizable: false,
                item,
                horizontal: StoredAlign::Start,
                vertical: StoredAlign::Start,
            },
            StoredSlot::Dock {
                region: StoredDockRegion::Right,
                size: StoredDockSize::Fraction(0.5),
                min_size: 2.,
                max_size: Some(30.),
                resizable: true,
                item: full,
                horizontal: StoredAlign::End,
                vertical: StoredAlign::Center,
            },
        ];
        assert_eq!(slot_number_fields(slots[2]), Some(6));
        assert_eq!(slot_number_fields(slots[3]), Some(10));
        for slot in slots {
            assert_eq!(
                slot_number_fields(slot),
                Some(wire_numbers(&serde_json::to_value(slot).unwrap()))
            );
        }
    }
    #[test]
    fn empty_lowered_leaf_and_widget_child_vectors_have_no_allocation() {
        let registry = cell_ui_eui::author_registry();
        let doc = LayoutDocument::new("empty leaf", UiLayoutNode::new("Label"));
        let parts = doc
            .builtin_ir_parts(&registry, LayoutBudget::default())
            .unwrap();
        assert_eq!(parts.len(), 1);
        assert!(parts[0].document.root.children.is_empty());
        assert_eq!(parts[0].document.root.children.capacity(), 0);
        assert_eq!(growth_capacity(0), Some(0));
        assert_eq!(vector::<UiElement>(growth_capacity(0).unwrap()), Some(0));
        assert_eq!(
            vector::<(eui::WidgetRef, StoredSlot)>(growth_capacity(0).unwrap()),
            Some(0)
        );
        for (len, capacity) in [(1, 4), (4, 4), (5, 8)] {
            assert_eq!(growth_capacity(len), Some(capacity));
            assert!(vector::<UiElement>(capacity).unwrap() > 0);
        }
    }
}
