//! Scope of a field or stylesheet change in the current, validated tree.
//! Slot validation reads the container's layout kind and effective Grid basis.
//! Revalidate an incoming edge using its real parent and current child fields.
use super::*;
use cell_ui::ChildLink;
use eui::declarative::{
    AuthoringInputShape, AuthoringValidationUpper, SlotParentKind, StyleSheetShape,
};
type Error = ProjectCommandError;
fn unsupported() -> Error {
    Error::new(
        cell_project::ProjectErrorCode::Unsupported,
        "UI factory does not expose the required author validation contract",
    )
}
fn add(
    total: &mut AuthoringValidationUpper,
    cost: Option<AuthoringValidationUpper>,
) -> Result<(), Error> {
    let c = cost.ok_or_else(unsupported)?;
    total.work_units = total
        .work_units
        .checked_add(c.work_units)
        .ok_or_else(|| budget("UI validation work overflow"))?;
    total.staged_bytes = total
        .staged_bytes
        .checked_add(c.staged_bytes)
        .ok_or_else(|| budget("UI validation staging overflow"))?;
    Ok(())
}
impl UiOwningWorking {
    pub(crate) fn rendered_incoming(&self, id: UiNodeId) -> Option<cell_ui::StoredSlot> {
        self.tree
            .placement(id)
            .filter(|p| {
                self.raw_node(p.parent)
                    .is_some_and(|n| n.resource_instance.is_none())
            })
            .map(|p| p.link.slot)
    }
    pub(super) fn validate_links(&self, id: UiNodeId, links: &[ChildLink]) -> Result<(), Error> {
        let n = self
            .raw_node(id)
            .ok_or_else(|| invalid("UI validation node is missing"))?;
        record_work(|s| s.local_validations += 1);
        let ok = cell_ui_eui::with_author_registry(|r| {
            cell_ui_eui::lowering::validate_local_authoring_links(
                n,
                self.tree.degree(id),
                links,
                self.rendered_incoming(id),
                &self.styles,
                r,
                |child| self.raw_node(child),
            )
        })
        .map_err(validation_error)?;
        if ok { Ok(()) } else { Err(unsupported()) }
    }
    fn grid(&self, n: &UiLayoutNode) -> bool {
        cell_ui_eui::with_author_registry(|r| {
            r.layout_descriptor(&n.tag)
                .is_some_and(|d| d.child_slot == SlotParentKind::Grid)
        })
    }
    pub(super) fn validate_part_count(&self, id: UiNodeId) -> Result<(), Error> {
        let max = LayoutBudget::default().max_nodes;
        if self.mounts == 0
            || self.tree.rendered_nodes(self.root()) <= max
            || self.raw_node(id).is_none()
        {
            return Ok(());
        }
        let mut part = id;
        while let Some(parent) = self.tree.parent(part) {
            if self
                .raw_node(parent)
                .is_none_or(|n| n.resource_instance.is_some())
            {
                break;
            }
            part = parent;
        }
        fn visit(root: &UiOwningWorking, id: UiNodeId, left: &mut usize) -> Result<(), Error> {
            let n = root
                .raw_node(id)
                .ok_or_else(|| invalid("missing mounted source"))?;
            *left = left
                .checked_sub(1 + usize::from(!n.visible))
                .ok_or_else(|| budget("UI lowered part node limit"))?;
            if n.resource_instance.is_none() {
                for l in root.tree.children(id) {
                    if matches!(l.slot, cell_ui::StoredSlot::Dock { .. }) {
                        *left = left
                            .checked_sub(1)
                            .ok_or_else(|| budget("UI lowered part node limit"))?;
                    }
                    visit(root, l.child, left)?;
                }
            }
            Ok(())
        }
        let mut left = max;
        visit(self, part, &mut left)
    }
    pub(crate) fn rendered_topology_work(&self) -> u64 {
        if self.mounts == 0
            || self.tree.rendered_nodes(self.root()) + 4 <= LayoutBudget::default().max_nodes
        {
            0
        } else {
            (self.live_nodes as u64) * (1 + self.nodes.height() as u64) * 64
        }
    }
    pub(super) fn validate_visibility_depth(&self, id: UiNodeId) -> Result<(), Error> {
        let mut depth = 0;
        let mut current = id;
        while let Some(p) = self.tree.placement(current) {
            let parent = self
                .raw_node(p.parent)
                .ok_or_else(|| invalid("visibility parent is missing"))?;
            if parent.resource_instance.is_some() {
                break;
            }
            depth += 1
                + usize::from(!parent.visible)
                + usize::from(matches!(p.link.slot, cell_ui::StoredSlot::Dock { .. }));
            current = p.parent;
        }
        fn visit(root: &UiOwningWorking, id: UiNodeId, depth: usize) -> Result<(), Error> {
            let node = root
                .raw_node(id)
                .ok_or_else(|| invalid("visibility target is missing"))?;
            let depth = depth + usize::from(!node.visible);
            if depth > LayoutBudget::default().max_depth {
                return Err(budget("UI lowered tree depth exceeds limit"));
            }
            if node.resource_instance.is_some() {
                return Ok(());
            }
            for link in root.tree.children(id) {
                visit(
                    root,
                    link.child,
                    depth + 1 + usize::from(matches!(link.slot, cell_ui::StoredSlot::Dock { .. })),
                )?;
            }
            Ok(())
        }
        visit(self, id, depth)
    }
    pub(super) fn validate_fields(&self, id: UiNodeId) -> Result<(), Error> {
        let n = self
            .raw_node(id)
            .ok_or_else(|| invalid("current UI field owner missing"))?;
        if self.grid(n) {
            self.validate_links(id, &self.tree.children(id).collect::<Vec<_>>())?;
        } else {
            self.validate_links(id, &[])?;
        }
        if let Some(p) = self.tree.placement(id) {
            self.validate_links(p.parent, std::slice::from_ref(&p.link))?;
        }
        Ok(())
    }
    fn price_head(
        &self,
        id: UiNodeId,
        growth: &[(UiNodeId, &str, u64)],
        sheet: StyleSheetShape,
        stylesheet_source: Option<&str>,
        edge: bool,
    ) -> Result<AuthoringValidationUpper, Error> {
        let n = self
            .raw_node(id)
            .ok_or_else(|| invalid("UI validation quote owner missing"))?;
        let incoming = self.rendered_incoming(id);
        let mut s = self.tree.input_shape(id).ok_or_else(unsupported)?;
        if let Some(slot) = incoming {
            s.add_slot_fields(cell_ui_eui::slot::authoring_slot_shape(slot))
                .ok_or_else(unsupported)?;
        }
        for &(owner, key, bytes) in growth {
            if owner == id {
                s.add_edit_upper(key, bytes).ok_or_else(unsupported)?;
            }
        }
        cell_ui_eui::with_author_registry(|r| {
            let mut cost = AuthoringValidationUpper::default();
            let wrapped = !n.visible
                || growth
                    .iter()
                    .any(|(owner, key, _)| *owner == id && *key == "visible");
            // A stylesheet edit preserves the lowered head's selector identity.
            // Selection still scans the complete sheet. Only matched rules can
            // feed declarations to its style/layout maps and factory parser.
            // Field edits can change id/class, so retain their original bound.
            let selected = |tag: &str, id: &str, classes: &str| -> Result<StyleSheetShape, Error> {
                let Some(css) = stylesheet_source else {
                    return Ok(sheet);
                };
                Ok(StyleSheetShape {
                    declarations: eui::StyleSheet::authoring_source_declarations_for_fields(
                        css, tag, id, classes,
                    )
                    .map_err(validation_error)?,
                    ..sheet
                })
            };
            let head = |tag: &str,
                        shape: AuthoringInputShape,
                        selected: StyleSheetShape,
                        root_edge: bool| {
                if edge {
                    r.authoring_edge_upper(tag, shape, selected)
                } else {
                    r.authoring_node_upper_for_position(tag, shape, selected, root_edge)
                }
            };
            let tag = cell_ui_eui::lowering::render_tag(n);
            let own = selected(
                tag,
                &n.name,
                n.attributes.get("class").map_or("", String::as_str),
            )?;
            add(&mut cost, head(tag, s, own, !wrapped && incoming.is_none()))?;
            if wrapped {
                add(
                    &mut cost,
                    head(
                        "Visibility",
                        cell_ui_eui::lowering::hidden_input_shape(incoming),
                        selected("Visibility", "", "")?,
                        incoming.is_none(),
                    ),
                )?;
                add(&mut cost, r.authoring_edge_upper(tag, s, own))?;
            }
            if edge && let Some(slot @ cell_ui::StoredSlot::Dock { region, .. }) = incoming {
                add(
                    &mut cost,
                    r.authoring_edge_upper(
                        region.tag(),
                        cell_ui_eui::slot::authoring_region_shape(slot).ok_or_else(unsupported)?,
                        selected(region.tag(), "", "")?,
                    ),
                )?;
            }
            Ok(cost)
        })
    }
    pub(crate) fn field_validation_upper(
        &self,
        id: UiNodeId,
        key: &str,
        bytes: u64,
    ) -> Result<AuthoringValidationUpper, Error> {
        self.fields_validation_upper(id, &[(id, key, bytes)])
    }
    pub(crate) fn fields_validation_upper(
        &self,
        id: UiNodeId,
        growth: &[(UiNodeId, &str, u64)],
    ) -> Result<AuthoringValidationUpper, Error> {
        let mut fee = self.price_head(id, growth, self.style_shape, None, false)?;
        if self.grid(self.raw_node(id).ok_or_else(unsupported)?) {
            for link in self.tree.children(id) {
                add(
                    &mut fee,
                    Some(self.price_head(link.child, growth, self.style_shape, None, true)?),
                )?;
            }
        }
        if let Some(parent) = self.tree.parent(id) {
            add(
                &mut fee,
                Some(self.price_head(parent, growth, self.style_shape, None, false)?),
            )?;
            add(
                &mut fee,
                Some(self.price_head(id, growth, self.style_shape, None, true)?),
            )?;
        }
        Ok(fee)
    }
    fn matches_style(&self, n: &UiLayoutNode, new: &str) -> Result<bool, Error> {
        let class = n.attributes.get("class").map(String::as_str).unwrap_or("");
        let test = |tag: &str, id: &str, classes: &str| -> Result<bool, Error> {
            Ok(self.styles.authoring_may_match_fields(tag, id, classes)
                || eui::StyleSheet::authoring_source_may_match_fields(new, tag, id, classes)
                    .map_err(validation_error)?)
        };
        if test(cell_ui_eui::lowering::render_tag(n), &n.name, class)?
            || (!n.visible && test("Visibility", "", "")?)
        {
            return Ok(true);
        }
        if let Some(cell_ui::StoredSlot::Dock { region, .. }) = self.rendered_incoming(n.id) {
            return test(region.tag(), "", "");
        }
        Ok(false)
    }
    /// Validate each affected container once. Its outgoing edge set is the
    /// same closure as individually rechecking every matched child: all Grid
    /// edges when its parent may change basis, otherwise each selected child.
    /// Quote and reducer borrow the same ordered, fallible edge iterator.
    fn visit_stylesheet_groups(
        &self,
        css: &str,
        mut visit: impl FnMut(
            UiNodeId,
            bool,
            &mut dyn Iterator<Item = Result<ChildLink, Error>>,
        ) -> Result<(), Error>,
    ) -> Result<(), Error> {
        if self.stylesheet() == css {
            return Ok(());
        }
        self.nodes.try_visit_borrowed(|id, image| {
            if matches!(image, UiNodeImage::Retired) {
                return Ok(());
            }
            let parent = self
                .raw_node(*id)
                .ok_or_else(|| invalid("missing current style owner"))?;
            let matched = self.matches_style(parent, css)?;
            let grid_edges = matched && self.grid(parent);
            let mut links = self.tree.children(*id).filter_map(|link| {
                if grid_edges {
                    return Some(Ok(link));
                }
                let selected = self
                    .raw_node(link.child)
                    .ok_or_else(|| invalid("missing current style child"))
                    .and_then(|node| self.matches_style(node, css));
                selected.map(|hit| hit.then_some(link)).transpose()
            });
            visit(*id, matched, &mut links)
        })
    }
    pub(super) fn validate_stylesheet_candidate(&self, next: &Self) -> Result<(), Error> {
        self.visit_stylesheet_groups(next.stylesheet(), |id, matched, edges| {
            let links = edges.collect::<Result<Vec<_>, _>>()?;
            if matched || !links.is_empty() {
                next.validate_links(id, &links)?;
            }
            Ok(())
        })
    }
    pub(super) fn stylesheet_validation_phases(
        &self,
        css: &str,
        sheet: StyleSheetShape,
    ) -> Result<(AuthoringValidationUpper, u64), Error> {
        let mut fee = AuthoringValidationUpper::default();
        let mut peak = 0;
        self.visit_stylesheet_groups(css, |id, matched, edges| {
            let mounted = self
                .raw_node(id)
                .ok_or_else(unsupported)?
                .resource_instance
                .is_some();
            let mut count = 0u64;
            let mut max_edge = 0;
            for link in edges {
                let link = link?;
                count += 1;
                if !mounted {
                    let edge = self.price_head(link.child, &[], sheet, Some(css), true)?;
                    max_edge = max_edge.max(edge.staged_bytes);
                    add(&mut fee, Some(edge))?;
                }
            }
            if !matched && count == 0 {
                return Ok(());
            }
            let parent = self.price_head(id, &[], sheet, Some(css), false)?;
            add(&mut fee, Some(parent))?;
            // The ordered ChildLink vector and Grid/Dock uniqueness sets are
            // transient within this parent. A nonempty Vec may start at four.
            let links = if count == 0 {
                0
            } else {
                count
                    .max(4)
                    .checked_mul(4 * size_of::<ChildLink>() as u64 + 128)
                    .ok_or_else(unsupported)?
            };
            add(
                &mut fee,
                Some(AuthoringValidationUpper {
                    work_units: links,
                    staged_bytes: links,
                }),
            )?;
            peak = peak.max(
                parent
                    .staged_bytes
                    .checked_add(links)
                    .and_then(|n| n.checked_add(max_edge))
                    .ok_or_else(unsupported)?,
            );
            Ok(())
        })?;
        Ok((fee, peak))
    }
    pub(super) fn stylesheet_validation_upper(
        &self,
        css: &str,
        sheet: StyleSheetShape,
    ) -> Result<AuthoringValidationUpper, Error> {
        self.stylesheet_validation_phases(css, sheet).map(|v| v.0)
    }
}
