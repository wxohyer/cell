//! Clipboard admission is driven by the request, including on replay. The
//! receipt alone cannot bound the source walk or the original CSS cascade.
use super::super::super::current_tree::{TreePlan, TreeScope};
use super::*;
use crate::layout_document::LayoutFragment;
use cell_semantics::SemanticValue as V;
use eui::declarative::{
    AuthoringInputShape as Head, AuthoringValidationUpper as Fee, StyleSheetShape,
};

pub(crate) fn handles(operation: &str) -> bool {
    matches!(operation, "ui.widget_paste" | "ui.widget_duplicate")
}

pub(crate) fn receipt_operation(delta: &Value) -> Option<&str> {
    if delta.field_path("/plan/kind")?.as_str()? != "tree" {
        return None;
    }
    delta
        .field_path("/request/operation")?
        .as_str()
        .filter(|s| handles(s))
}

pub(crate) fn work(root: &UiOwningWorking, input: u64) -> Result<u64, ProjectCommandError> {
    // Before inspecting any refs the selected forest can occupy at most
    // the installed tree. Normalization walks at most one parent chain per
    // full reference. The quote reads cached shapes, never the source text.
    let levels = (root.nodes.height() + root.names.height() + 4) as u64;
    add(
        mul(root.live_nodes as u64, 96 * levels)?,
        mul(input, 256 + 16 * levels)?,
    )
}

fn parser(bytes: u64) -> Result<u64, ProjectCommandError> {
    // The fragment uses tagged content, including serde Content pairs and
    // nested vectors. Allow four capacity-growth slots per two-byte array
    // entry plus string scratch and typed sparse maps. No validation or
    // destination allocation is performed by this temporary decoder.
    let slot = size_of::<Value>() as u64 + 16;
    add(8192, mul(bytes, 2 * slot + 96)?)
}

pub(crate) fn scratch(
    op: &str,
    request: u64,
    wire: Option<u64>,
) -> Result<u64, ProjectCommandError> {
    if request > MAX_REQUEST_BYTES as u64 {
        return Err(budget("UI copy request exceeds limit"));
    }
    // A selection uses two sets of full widget references and destination counts. A
    // paste may instead need the strict, bounded external fragment parser.
    let mut bytes = if op == "ui.widget_paste" {
        parser(request)?
    } else {
        add(4096, mul(request, 8)?)?
    };
    if let Some(wire) = wire {
        bytes = add(
            bytes,
            blueprint_editor::behavior::graph_actions::request_decode_scratch_upper(request)?,
        )?;
        // Inverse cause verification excludes IDs created by this receipt.
        bytes = add(bytes, add(1024, mul(wire, 2)?)?)?;
    }
    Ok(bytes)
}

fn accumulate(fee: &mut Fee, addition: Fee) -> Result<(), ProjectCommandError> {
    fee.staged_bytes = add(fee.staged_bytes, addition.staged_bytes)?;
    fee.work_units = add(fee.work_units, addition.work_units)?;
    Ok(())
}

#[derive(Default)]
struct Forest {
    scope: TreeScope,
    images: Shape,
    validation: Fee,
    source: Fee,
    max_name: usize,
}
impl Forest {
    fn destination(
        &mut self,
        root: &UiOwningWorking,
        parent: UiNodeId,
        count: usize,
    ) -> Result<(), ProjectCommandError> {
        self.scope.copy_destination(root, parent);
        self.scope.work = add(
            self.scope.work,
            mul(count as u64, (root.tree.degree(parent) + count) as u64)?,
        )?;
        accumulate(
            &mut self.validation,
            TreePlan::copy_parent_upper(root, parent)?,
        )
    }

    fn member(
        &mut self,
        root: &UiOwningWorking,
        n: &UiLayoutNode,
        depth: usize,
        styles: Option<StyleSheetShape>,
        foreign: bool,
    ) -> Result<(), ProjectCommandError> {
        let (mut image, mut head) = root.tree.copy_fields(n, foreign)?;
        self.max_name = self.max_name.max(n.name.len());
        // Each copy owns one incoming edge. Root adaptation can change the
        // Slot variant. Bound the placement, item lengths, two anchor axes
        // or Dock region, and all arrays of the closed StoredSlot wire.
        image = image.checked_add(Shape {
            records: 1,
            compact_bytes: 1280,
            objects: 9,
            fields: 40,
            arrays: 4,
            items: 10,
            strings: 56,
        })?;
        if let Some(sheet) = styles.filter(|_| foreign) {
            accumulate(
                &mut self.source,
                TreePlan::copy_head_upper(root, sheet, &n.tag, head, n.visible, false)?,
            )?;
        }
        // The name suffix is ASCII, at most "_copy_10001". Materialization
        // can turn every source declaration into a separate raw attribute.
        head.text_bytes = add(head.text_bytes, 12)?;
        if let Some(sheet) = styles {
            accumulate(
                &mut self.source,
                TreePlan::copy_head_upper(root, sheet, &n.tag, head, n.visible, true)?,
            )?;
            let d = sheet.declarations;
            let entries = add(d.entries, head.inline_style_bytes / 2)?;
            let text = add(
                add(d.key_bytes, d.value_bytes)?,
                add(head.inline_style_bytes, mul(entries, 7)?)?,
            )?;
            head.text_bytes = add(head.text_bytes, text)?;
            head.attributes = add(head.attributes, entries)?;
            head.fields = Some(
                head.fields
                    .unwrap_or_default()
                    .plus(d.fields)
                    .ok_or_else(overflow)?,
            );
            image = image.checked_add(Shape {
                compact_bytes: add(mul(text, 6)?, mul(entries, 8)?)?,
                strings: mul(entries, 2)?,
                fields: entries,
                ..Shape::default()
            })?;
            accumulate(
                &mut self.source,
                TreePlan::copy_head_upper(root, root.style_shape, &n.tag, head, n.visible, true)?,
            )?;
        }
        accumulate(
            &mut self.validation,
            TreePlan::copy_head_upper(root, root.style_shape, &n.tag, head, n.visible, false)?,
        )?;
        self.scope.nodes += 1;
        self.scope.edges += 1;
        self.scope.ancestors += 2 * depth;
        self.scope.record_bytes = add(self.scope.record_bytes, image.compact_bytes)?;
        self.images = self.images.checked_add(image)?;
        Ok(())
    }

    fn visit(
        &mut self,
        root: &UiOwningWorking,
        id: UiNodeId,
        depth: usize,
        styles: Option<StyleSheetShape>,
        removed: &BTreeSet<UiNodeId>,
    ) -> Result<(), ProjectCommandError> {
        if removed.contains(&id) {
            return Ok(());
        }
        let n = root
            .raw_node(id)
            .ok_or_else(|| invalid("missing UI copy member"))?;
        self.member(root, n, depth, styles, false)?;
        for link in root.tree.children(id) {
            self.visit(root, link.child, depth + 1, styles, removed)?;
        }
        Ok(())
    }

    fn quote(
        root: &UiOwningWorking,
        r: &SemanticActionRequest,
        input: u64,
        removed: &BTreeSet<UiNodeId>,
    ) -> Result<Self, ProjectCommandError> {
        if input > MAX_REQUEST_BYTES as u64 {
            return Err(budget("UI copy request exceeds limit"));
        }
        let mut result = Self::default();
        let target = root
            .local_property_node(&r.target)
            .ok_or_else(|| invalid("missing UI copy target"))?
            .id;
        let paste = r.operation.as_str() == "ui.widget_paste";
        if paste && let Some(V::Text(payload)) = r.arguments.get("ui.fragment") {
            if r.arguments.len() != 1 || payload.len() as u64 > input {
                return Err(invalid("invalid UI fragment request"));
            }
            let limits = LayoutBudget::default();
            let fragment = LayoutFragment::parse(payload, limits).map_err(validation_error)?;
            let count = fragment.nodes.len();
            if count == 0 || count > limits.max_nodes || fragment.roots.len() > count {
                return Err(invalid("invalid UI fragment size"));
            }
            if !fragment.public_slots.is_empty() {
                return Err(ProjectCommandError::new(
                    cell_project::ProjectErrorCode::Unsupported,
                    "copying UI public slots requires a resource transaction",
                ));
            }
            let (sheet, parse, _, _) = sheet_quote(root, &fragment.stylesheet)?;
            // Decode, standalone wrapper validation and the separate source
            // sheet used to preserve appearance during insertion.
            result.source.staged_bytes = add(parser(payload.len() as u64)?, mul(parse, 2)?)?;
            let wrapper = Head::widget("OverlayPanel", count + 64, "").ok_or_else(overflow)?;
            accumulate(
                &mut result.source,
                TreePlan::copy_head_upper(root, sheet, "OverlayPanel", wrapper, true, false)?,
            )?;
            result.destination(root, target, fragment.roots.len())?;
            let depth = (root.tree.depth(target) + count).min(limits.max_depth);
            for n in &fragment.nodes {
                result.member(root, n, depth, Some(sheet), true)?;
            }
        } else {
            let ids = TreeScope::copy_sources(root, r)?;
            let mut destinations = BTreeMap::new();
            for id in ids {
                let parent = if paste {
                    target
                } else {
                    root.tree
                        .parent(id)
                        .ok_or_else(|| invalid("missing copy parent"))?
                };
                *destinations.entry(parent).or_insert(0) += 1;
                result.visit(
                    root,
                    id,
                    root.tree.depth(parent) + 1,
                    (!paste).then_some(root.style_shape),
                    removed,
                )?;
                if paste {
                    // ui.source may have a different ancestor path from
                    // the target. The planner reads those sibling IDs too.
                    for p in std::iter::successors(root.tree.parent(id), |id| root.tree.parent(*id))
                    {
                        result.scope.work += 1 + root.tree.degree(p) as u64;
                    }
                }
            }
            for (parent, count) in destinations {
                result.destination(root, parent, count)?;
            }
        }
        let count = result.scope.nodes;
        if count == 0
            || root.live_nodes.saturating_sub(removed.len()) + count as usize
                > LayoutBudget::default().max_nodes
        {
            return Err(budget("copy exceeds UI node limit"));
        }
        // Identity map, normalized source rows, child lists and name set;
        // a malformed proof can carry much smaller fields than this source.
        let maps = mul(
            count,
            4096 + 8 * (size_of::<UiLayoutNode>() + size_of::<cell_ui::ChildLink>()) as u64,
        )?;
        let data = add(maps, mul(result.images.compact_bytes, 6)?)?;
        result.source.staged_bytes = add(result.source.staged_bytes, data)?;
        // born checks preceding steps for identity collisions; default Grid
        // placement may inspect every cell occupied earlier in the batch.
        let visits = add(
            result.scope.work,
            add(result.scope.ancestors as u64, mul(count, count)?)?,
        )?;
        result.scope.work = mul(
            visits,
            (root.nodes.height() + root.names.height() + 4) as u64,
        )?;
        Ok(result)
    }

    fn extra(&self, root: &UiOwningWorking) -> Result<Peak, ProjectCommandError> {
        // Source names are unique. Their "_copy" / "_copy_N" sequences
        // are pairwise disjoint; every failed probe consumes a distinct
        // installed name. One walk therefore covers the entire forest.
        let names = tree_images::name_walk(root, self.max_name + 5, 1, self.scope.nodes as usize)?;
        add_upper(
            names,
            Peak {
                work_units: add(self.source.work_units, mul(2, self.source.staged_bytes)?)?,
                staged_bytes: self.source.staged_bytes,
                resident_bytes: self.source.staged_bytes,
            },
        )
    }
}

pub(super) fn prepare(
    root: &UiOwningWorking,
    r: &SemanticActionRequest,
    input: u64,
) -> Result<Peak, ProjectCommandError> {
    let q = Forest::quote(root, r, input, &BTreeSet::new())?;
    let mut extra = q.extra(root)?;
    extra = add_upper(extra, tree_depth_check(root, q.scope.nodes)?)?;
    let wire = q.images.checked_add(Shape::request_values(r, input)?)?;
    add_upper(
        tree(root, q.scope, input, q.validation, true, wire)?.peak,
        extra,
    )
}

pub(super) fn verification(
    root: &UiOwningWorking,
    records: &Value,
    original: (&Value, u64),
    reverse: bool,
) -> Result<Peak, ProjectCommandError> {
    let mut removed = BTreeSet::new();
    let steps = records
        .get("steps")
        .and_then(Value::as_array)
        .ok_or_else(|| invalid("missing copy steps"))?;
    for step in steps {
        if !step.get("before").is_some_and(Value::is_null)
            || step.get("after").is_none_or(Value::is_null)
        {
            return Err(invalid("UI copy must consist only of births"));
        }
        if reverse && step.get("kind").and_then(Value::as_str) == Some("node") {
            let id = step
                .get("id")
                .and_then(Value::as_str)
                .and_then(effect::canonical_id)
                .ok_or_else(|| invalid("invalid copy identity"))?;
            removed.insert(id);
        }
    }
    let request = SemanticActionRequest::deserialize(original.0).map_err(invalid)?;
    let q = Forest::quote(root, &request, original.1, &removed)?;
    if steps.len() as u64 != q.scope.nodes * 2 {
        return Err(invalid("UI copy receipt differs from selected forest"));
    }
    let mut extra = q.extra(root)?;
    extra.work_units = add(extra.work_units, q.scope.work)?;
    Ok(extra)
}
