//! PropertyTopology::validate_scope 的独立预付费用。
//! 只投影原 expected-image 校验新增的 clone、retain 与 exact 比较，不重复
//! validate_graph_shape。调用者把 staged_bytes 加到已有外部结果/DTO 的存活费用；
//! 不能直接与整个 domain stage 取 max，因为 expected 与外部 receipt 同时存活。
use super::*;

// These positional serializers must be reaudited if an author DTO gains fields.
const _: fn(GraphData) = |GraphData {
                              nodes: _,
                              connections: _,
                              presentation: _,
                          }| {};
const _: fn(NodeData) = |NodeData {
                             id: _,
                             template: _,
                             title: _,
                             enabled: _,
                             property: _,
                             format_text_arguments: _,
                             pins: _,
                             dynamic_pins: _,
                         }| {};
const _: fn(blueprint_definition::GraphPresentation) =
    |blueprint_definition::GraphPresentation {
         nodes: _,
         comments: _,
         groups: _,
         group_pins: _,
         routes: _,
     }| {};
const _: fn(blueprint_definition::WireRoute) = |blueprint_definition::WireRoute {
                                                    id: _,
                                                    connection: _,
                                                    points: _,
                                                    name: _,
                                                }| {};
const _: fn(blueprint_definition::CommentBox) =
    |blueprint_definition::CommentBox {
         id: _,
         title: _,
         position: _,
         size: _,
         color: _,
         members: _,
     }| {};
const _: fn(blueprint_definition::CollapsedGroup) =
    |blueprint_definition::CollapsedGroup {
         id: _,
         title: _,
         members: _,
         parent: _,
         position: _,
         size: _,
     }| {};

/// 仅保存局部 writer 不会改变的 membership 数量；N/P/E 使用 Working 当前根。
/// GroupMove 只改 position；property/delete 完整安装时重新冷建。
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct ScopeShape {
    pub(super) groups: u64,
    pub(super) comment_members: u64,
    pub(super) group_members: u64,
    pub(super) group_pins: u64,
}
impl ScopeShape {
    /// 冷边界只访问集合头与 Vec.len；调用者须事前支付该额外 source 遍历。
    pub(super) fn build(definition: &BlueprintDefinition) -> Result<Self, ProjectCommandError> {
        let mut shape = Self::default();
        for graph in &definition.graphs {
            let p = &graph.data.presentation;
            shape.groups = sum(&[shape.groups, p.groups.len() as u64])?;
            for comment in p.comments.values() {
                shape.comment_members =
                    sum(&[shape.comment_members, comment.members.len() as u64])?;
            }
            for group in p.groups.values() {
                shape.group_members = sum(&[shape.group_members, group.members.len() as u64])?;
            }
            for pins in p.group_pins.values() {
                shape.group_pins = sum(&[shape.group_pins, pins.len() as u64])?;
            }
        }
        Ok(shape)
    }
}
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct ScopeUpper {
    pub(super) work_units: u64,
    pub(super) staged_bytes: u64,
}
fn mul(a: u64, b: u64) -> Result<u64, ProjectCommandError> {
    a.checked_mul(b)
        .ok_or_else(|| invalid("property scope fee overflow"))
}
fn levels(n: u64) -> u64 {
    u64::from(u64::BITS - n.max(1).leading_zeros())
}
fn tree_comparisons(n: u64) -> Result<u64, ProjectCommandError> {
    // Rust BTree B=6，每层至多11次键比较；二进制位数是树高的保守界。
    mul(11, levels(n))
}
fn set_native(n: u64) -> Result<u64, ProjectCommandError> {
    if n == 0 {
        return Ok(0);
    }
    let nodes = 1 + (n - 1) / 5;
    sum(&[
        mul(
            nodes,
            (11 * size_of::<NodeId>() + 12 * size_of::<usize>() + 256) as u64,
        )?,
        // collect/sort 的 ID Vec 及 merge scratch，沿用现有 bulk-set 容量口径。
        mul(n, 2 * size_of::<NodeId>() as u64)?,
        128,
    ])
}
#[derive(Clone, Copy, Debug, Default)]
struct Counts {
    before_nodes: u64,
    after_nodes: u64,
    pins: u64,
    before_edges: u64,
    after_edges: u64,
    routes: u64,
    members: ScopeShape,
}
fn upper(
    c: Counts,
    clone_native: u64,
    canonical: u64,
    passes: u64,
) -> Result<ScopeUpper, ProjectCommandError> {
    let n = c.before_nodes;
    let g = c.members.groups;
    // target 原本可以没有 presentation。insert 在已克隆的 BTree 中可能逐层
    // 分裂，并新增根；每层两节点上界不依赖 source 的叶是否刚好满载。
    let layout_node = (11 * (size_of::<NodeId>() + size_of::<NodePresentation>())
        + 12 * size_of::<usize>()
        + 256) as u64;
    let layout_insert = mul(mul(2, sum(&[levels(n), 1])?)?, layout_node)?;
    let clone_native = sum(&[clone_native, layout_insert])?;
    // 新 map entry 的完整 NodeId、四个有限 f32 和固定字段／标点。
    let layout_wire = sum(&[
        ("bpnode:".len() + 36 + 2 + 1 + 1) as u64,
        r#"{"position":[,],"size":[,]}"#.len() as u64,
        4 * 24,
    ])?;
    let canonical = sum(&[canonical, layout_wire])?;
    let node_cmp = tree_comparisons(n)?;
    let group_cmp = tree_comparisons(g)?;
    let id_bytes = 2 * size_of::<NodeId>() as u64;
    let edge_bytes = 2 * size_of::<ConnectionData>() as u64;
    let tree_visits = sum(&[
        mul(n, node_cmp)?,  // ids.collect
        mul(g, group_cmp)?, // groups.collect
        mul(n, node_cmp)?,  // presentation.nodes.retain
        mul(c.members.comment_members, node_cmp)?,
        mul(c.members.group_members, node_cmp)?,
        mul(g, group_cmp)?, // parent membership
        mul(g, group_cmp)?, // group_pins 按 key 查 group；空 list 数也不超过 G。
        mul(2, node_cmp)?,  // target layout 的 get / insert。
    ])?;
    let group_pin_visits = mul(
        c.members.group_pins,
        sum(&[
            // group.members.contains + nodes.iter.any + 命中节点的 pins.position。
            // group members 在前面的 shape admission 中已经是有效节点集合。
            c.members.group_members.min(n),
            n,
            c.pins,
        ])?,
    )?;
    let edge_visits = sum(&[
        mul(2, mul(c.before_edges, c.after_edges)?)?, // retain + unrelated-removal any
        mul(c.routes, c.before_edges.min(c.after_edges))?, // routes.retain/contains
    ])?;
    let searches = sum(&[mul(2, n)?, c.after_nodes])?;
    let per_work = sum(&[
        mul(2, clone_native)?, // expected clone / target clone，加完整 typed equality。
        mul(4, canonical)?,    // 两次 canonical 输出及 Vec equality 两侧读取。
        mul(sum(&[tree_visits, group_pin_visits, searches])?, id_bytes)?,
        mul(edge_visits, edge_bytes)?,
    ])?;
    let sets = sum(&[set_native(n)?, set_native(g)?])?;
    let canonical_buffers = sum(&[mul(4, canonical)?, 2 * 32])?;
    // retain_graph 的两个 sets 在函数返回就释放，随后 exact_json_eq 才分配
    // 两个 canonical Vec。expected 活到校验末尾；不是 sets+buffers 同峰。
    Ok(ScopeUpper {
        work_units: mul(passes, per_work)?,
        staged_bytes: sum(&[clone_native, sets.max(canonical_buffers)])?,
    })
}

pub(super) fn upper_prepare(
    state: &Working,
    request_wire: u64,
    request_native: u64,
    final_pin_count: u64,
    scope_author_bytes: u64,
    scope_wire_bytes: u64,
) -> Result<ScopeUpper, ProjectCommandError> {
    let members = state
        .base
        .create_profiles
        .0
        .as_ref()
        .ok_or_else(|| invalid("property scope Program profile missing"))?
        .scope;
    let nodes = state.indexes().live_count() as u64;
    let edges = state.wires.as_ref().map_or(0, |w| w.edge_count()) as u64;
    let pins = sum(&[state.indexes().live_pin_count() as u64, final_pin_count])?;
    // 原 root 的公开 native counter 已覆盖 before image 与旧 target；新增
    // target 内容由同一次请求的 PinGrowth 投影单独供给，不扫描作者正文。
    // 大目标/大局部delta也会fallback到本producer，fresh=0不能免除请求的
    // 非Pin作者值增长；沿用现闭集请求到作者DTO的四份native转换口径。
    let clone_native = sum(&[
        state.retained_native,
        scope_author_bytes,
        mul(4, request_native)?,
    ])?;
    let canonical = sum(&[
        state.encoded_upper_bound as u64,
        mul(6, request_wire)?,
        scope_wire_bytes,
    ])?;
    upper(
        Counts {
            before_nodes: nodes,
            after_nodes: nodes,
            pins,
            before_edges: edges,
            after_edges: edges,
            routes: edges, // 正式作者 route 唯一对应现有 edge。
            members,
        },
        clone_native,
        canonical,
        2,
    )
}

// GraphData/NodeData/GraphPresentation 的 derive decoder 接受 struct sequence；
// 缺省 presentation/map 也合法。只借用原 Value，绝不先反序列化后再收费。
pub(super) fn field<'a>(
    value: &'a serde_json::Value,
    name: &str,
    index: usize,
) -> Option<&'a serde_json::Value> {
    value
        .as_object()
        .and_then(|m| m.get(name))
        .or_else(|| value.as_array().and_then(|a| a.get(index)))
}
pub(super) fn array(value: Option<&serde_json::Value>) -> &[serde_json::Value] {
    value
        .and_then(serde_json::Value::as_array)
        .map_or(&[], Vec::as_slice)
}
fn object_len(value: Option<&serde_json::Value>) -> u64 {
    value
        .and_then(serde_json::Value::as_object)
        .map_or(0, |m| m.len()) as u64
}
fn sum_member_lengths(
    value: Option<&serde_json::Value>,
    name: &str,
    index: usize,
) -> Result<u64, ProjectCommandError> {
    value
        .and_then(serde_json::Value::as_object)
        .into_iter()
        .flat_map(|m| m.values())
        .try_fold(0, |n, v| {
            sum(&[n, array(field(v, name, index)).len() as u64])
        })
}
fn image_counts(image: &serde_json::Value) -> Result<Counts, ProjectCommandError> {
    let data = image
        .get("data")
        .ok_or_else(|| invalid("property scope image data missing"))?;
    let nodes = array(field(data, "nodes", 0));
    let edges = array(field(data, "connections", 1)).len() as u64;
    let p = field(data, "presentation", 2);
    let groups = p.and_then(|p| field(p, "groups", 2));
    let comments = p.and_then(|p| field(p, "comments", 1));
    let group_pins = p.and_then(|p| field(p, "group_pins", 3));
    let pins = nodes.iter().try_fold(0, |n, node| {
        sum(&[n, array(field(node, "pins", 6)).len() as u64])
    })?;
    let gp = group_pins
        .and_then(serde_json::Value::as_object)
        .into_iter()
        .flat_map(|m| m.values())
        .try_fold(0, |n, v| sum(&[n, v.as_array().map_or(0, Vec::len) as u64]))?;
    Ok(Counts {
        before_nodes: nodes.len() as u64,
        after_nodes: nodes.len() as u64,
        pins,
        before_edges: edges,
        after_edges: edges,
        routes: object_len(p.and_then(|p| field(p, "routes", 4))),
        members: ScopeShape {
            groups: object_len(groups),
            comment_members: sum_member_lengths(comments, "members", 5)?,
            group_members: sum_member_lengths(groups, "members", 2)?,
            group_pins: gp,
        },
    })
}
/// Compact JSON syntax for the closed current TopologyImage/GraphData DTOs.
/// Existing keys/text are counted as text, never as a native BTree capacity.
/// Struct-sequence field names and omitted current defaults are explicit
/// grammar allowances. This walk borrows the already prepaid wire Value.
fn canonical_image_upper(value: &serde_json::Value) -> Result<u64, ProjectCommandError> {
    #[derive(Default)]
    struct Syntax {
        utf8: u64,
        strings: u64,
        scalars: u64,
        entries: u64,
        items: u64,
        containers: u64,
    }
    fn visit(value: &serde_json::Value, s: &mut Syntax) -> Result<(), ProjectCommandError> {
        match value {
            serde_json::Value::String(text) => {
                s.utf8 = sum(&[s.utf8, text.len() as u64])?;
                s.strings = sum(&[s.strings, 1])?;
            }
            serde_json::Value::Array(items) => {
                s.containers = sum(&[s.containers, 1])?;
                s.items = sum(&[s.items, items.len() as u64])?;
                for value in items {
                    visit(value, s)?;
                }
            }
            serde_json::Value::Object(fields) => {
                s.containers = sum(&[s.containers, 1])?;
                s.entries = sum(&[s.entries, fields.len() as u64])?;
                for (key, value) in fields {
                    s.utf8 = sum(&[s.utf8, key.len() as u64])?;
                    s.strings = sum(&[s.strings, 1])?;
                    visit(value, s)?;
                }
            }
            _ => s.scalars = sum(&[s.scalars, 1])?,
        }
        Ok(())
    }
    let mut s = Syntax::default();
    visit(value, &mut s)?;
    let key = |name: &str| compact_count(name);
    // GraphData's omitted presentation introduces its object and five maps;
    // an existing presentation may independently omit those same five maps.
    let presentation_maps = ["nodes", "comments", "groups", "group_pins", "routes"]
        .iter()
        .try_fold(2u64, |n, k| sum(&[n, key(k)?, 4]))?;
    let presentation = sum(&[key("presentation")?, 2, presentation_maps])?;
    // Current NodeProperty defaults/optional fields which may be absent from
    // map/struct-sequence input but have non-skipped compact output. Charging
    // this union per source container is conservative and data-shaped.
    let nulls = [
        "ty",
        "field",
        "variant",
        "body",
        "import",
        "operation",
        "name",
        "parent",
    ]
    .iter()
    .try_fold(0u64, |n, k| sum(&[n, key(k)?, 6]))?;
    let override_maps = ["input_overrides", "parameter_overrides"]
        .iter()
        .try_fold(0u64, |n, k| sum(&[n, key(k)?, 4]))?;
    let defaults = sum(&[
        presentation,
        presentation_maps,
        nulls,
        override_maps,
        key("version")?,
        26,
    ])?;
    let sequence_key = key("format_text_arguments")? + 1;
    sum(&[
        mul(s.utf8, 6)?,
        mul(s.strings, 2)?,
        mul(s.scalars, 24)?,
        mul(s.entries, 2)?,
        s.items,
        mul(s.containers, 2)?,
        mul(s.items, sequence_key)?,
        mul(s.containers, defaults)?,
    ])
}
pub(super) fn upper_transition(
    delta: &serde_json::Value,
) -> Result<ScopeUpper, ProjectCommandError> {
    let patch = delta
        .get("property_topology")
        .ok_or_else(|| invalid("property scope patch missing"))?;
    let before = patch
        .get("before")
        .ok_or_else(|| invalid("property scope before missing"))?;
    let after = patch
        .get("after")
        .ok_or_else(|| invalid("property scope after missing"))?;
    let mut c = image_counts(before)?;
    let a = image_counts(after)?;
    c.after_nodes = a.before_nodes;
    c.after_edges = a.before_edges;
    // expected 的 target 可以来自 after；按最大目标 node 预付，无法规范解析
    // 的Ref/ID不允许把费用降为零。余图保留before，故无需平方整个payload。
    let after_data = &after["data"];
    let mut target_native = 0;
    let mut target_pins = 0;
    let mut target_canonical = 0;
    for node in array(field(after_data, "nodes", 0)) {
        target_native = target_native.max(native(node, true)?);
        target_canonical = target_canonical.max(canonical_image_upper(node)?);
        target_pins = target_pins.max(array(field(node, "pins", 6)).len() as u64);
    }
    c.pins = sum(&[c.pins, target_pins])?;
    let clone_native = sum(&[native(before, true)?, target_native])?;
    let canonical = canonical_image_upper(before)?
        .checked_add(target_canonical)
        .ok_or_else(|| invalid("property scope canonical growth overflow"))?
        .max(canonical_image_upper(after)?);
    upper(c, clone_native, canonical, 3)
}

/// fee-only 借用入口；不验证身份、不授予执行权限。
pub(super) fn graph_nodes(data: &serde_json::Value) -> &[serde_json::Value] {
    array(field(data, "nodes", 0))
}
pub(super) fn graph_connections(data: &serde_json::Value) -> &[serde_json::Value] {
    array(field(data, "connections", 1))
}
pub(super) fn node_pins(node: &serde_json::Value) -> &[serde_json::Value] {
    array(field(node, "pins", 6))
}
pub(super) fn node_property(node: &serde_json::Value) -> Option<&serde_json::Value> {
    field(node, "property", 4)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::program_adapter::incremental::topology::TopologyImage;
    #[test]
    fn accepted_sequence_structs_and_default_presentation_expand_canonically() {
        let uuid = "018f4e6a-1234-7abc-8def-123456789abc";
        let node = serde_json::json!([
            format!("bpnode:{uuid}"), "float", "Float", true,
            {"kind":"float","value":0.0}, 1, [format!("bppin:{uuid}")]
        ]);
        for presentation in [None, Some(serde_json::json!([{}, {}, {}, {}, {}]))] {
            let mut data = vec![serde_json::json!([node.clone()]), serde_json::json!([])];
            if let Some(presentation) = presentation {
                data.push(presentation);
            }
            let raw = serde_json::json!({"data": data, "events": [], "handlers": []});
            let typed: TopologyImage = serde_json::from_value(raw.clone()).unwrap();
            let counts = image_counts(&raw).unwrap();
            assert_eq!(counts.before_nodes, typed.data.nodes.len() as u64);
            assert_eq!(counts.pins, 1);
            assert_eq!(node_pins(&graph_nodes(&raw["data"])[0]).len(), 1);
            assert_eq!(
                node_property(&graph_nodes(&raw["data"])[0]).unwrap()["kind"],
                "float"
            );
            assert!(compact_count(&typed).unwrap() > compact_count(&raw).unwrap());
            assert!(compact_count(&typed).unwrap() <= canonical_image_upper(&raw).unwrap());
        }
    }
    #[test]
    fn scope_edge_cross_product_is_checked_before_iteration() {
        let error = upper(
            Counts {
                before_edges: u64::MAX,
                after_edges: 2,
                ..Default::default()
            },
            0,
            0,
            3,
        )
        .unwrap_err();
        assert!(error.message.contains("scope"));
    }
}
