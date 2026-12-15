//! Cached subtree totals for allocation-free preflight. A payload change
//! updates only the member and its current ancestors. Link replay transfers
//! the entire existing subtree weight without reading any descendant.
use super::*;
use blueprint_editor::BlueprintDefinitionWitnessShape as ImageShape;
#[derive(Clone, Copy, Default)]
pub(super) struct Weight {
    pub(super) nodes: usize,
    pub(super) images: ImageShape,
    pub(super) mounts: usize,
    pub(super) bytes: usize,
    pub(super) hidden: usize,
    pub(super) native: usize,
    pub(super) owned: usize,
    pub(super) name_native: usize,
}
pub(super) fn btree<K, V>(len: usize) -> usize {
    if len == 0 {
        return 0;
    }
    (1 + (len - 1) / 5)
        * (11 * (std::mem::size_of::<K>() + std::mem::size_of::<V>())
            + 12 * std::mem::size_of::<usize>()
            + 256)
}
impl Weight {
    fn plus(self, other: Self) -> Self {
        Self {
            nodes: self.nodes + other.nodes,
            images: self
                .images
                .checked_add(other.images)
                .expect("bounded UI shape totals"),
            mounts: self.mounts + other.mounts,
            bytes: self.bytes + other.bytes,
            hidden: self.hidden + other.hidden,
            native: self.native + other.native,
            owned: self.owned + other.owned,
            name_native: self.name_native + other.name_native,
        }
    }
    fn minus(self, other: Self) -> Self {
        Self {
            nodes: self.nodes - other.nodes,
            mounts: self.mounts - other.mounts,
            images: ImageShape {
                records: self.images.records - other.images.records,
                compact_bytes: self.images.compact_bytes - other.images.compact_bytes,
                fields: self.images.fields - other.images.fields,
                objects: self.images.objects - other.images.objects,
                arrays: self.images.arrays - other.images.arrays,
                items: self.images.items - other.images.items,
                strings: self.images.strings - other.images.strings,
            },
            bytes: self.bytes - other.bytes,
            hidden: self.hidden - other.hidden,
            native: self.native - other.native,
            owned: self.owned - other.owned,
            name_native: self.name_native - other.name_native,
        }
    }
    fn edge(link: ChildLink) -> Self {
        let mut shape = ImageShape::from_value(&link).expect("validated link codec");
        // Every placement can carry all three stable (parent,prev,next)
        // IDs in either direction, independently of the cut order.
        shape.compact_bytes += 224;
        shape.objects += 1;
        shape.fields += 4;
        shape.strings += 7;
        Self {
            images: shape,
            ..Self::default()
        }
    }
    fn measure(n: &UiLayoutNode) -> Self {
        let attrs = n.attributes.len() as u64;
        // The canonical writer counts the real escaped field strings and
        // attributes with an empty children array. Edges have their own
        // stable records; a wide unchanged parent is never serialized here.
        let bytes = crate::author_codec::node_fields_bytes(n).expect("validated current shell");
        let mut native = n.tag.capacity() + n.name.capacity() + n.text.capacity() + 3 * 32;
        native += btree::<String, String>(n.attributes.len());
        for (k, v) in &n.attributes {
            native += k.capacity() + v.capacity() + 64;
        }
        if let Some(resource) = &n.resource_instance {
            if let Some(db::AssetKind::Custom(kind)) = &resource.resource.expected_kind {
                native += kind.capacity() + 32;
            }
            native += btree::<
                blueprint_definition::ExportId,
                crate::resource_instance::UiConstructorProperty,
            >(resource.properties.len());
            for prop in resource.properties.values() {
                native += usize::try_from(
                    blueprint_editor::BlueprintDefinitionWitnessShape::constructor_native(
                        &prop.signature,
                        &prop.value,
                    )
                    .expect("bounded decoded constructor"),
                )
                .expect("native UI constructor fits memory");
            }
        }
        Self {
            images: ImageShape {
                records: 1,
                compact_bytes: bytes as u64,
                objects: 3,
                fields: 9 + attrs,
                strings: 14 + 2 * attrs,
                arrays: 1,
                items: 0,
            },
            mounts: usize::from(n.resource_instance.is_some()),
            bytes,
            nodes: 1,
            native,
            owned: 0,
            name_native: n.name.len() + 2 * std::mem::size_of::<usize>() + 64,
            hidden: usize::from(!n.visible),
        }
    }
}
#[derive(Clone, Copy, Default)]
pub(super) struct NodeWeights {
    pub(super) own: Weight,
    pub(super) shape: eui::declarative::AuthoringInputShape,
    pub(super) subtree: Weight,
}
impl CurrentTreeIndex {
    pub(super) fn build_weights(&mut self, doc: &LayoutDocument) {
        fn visit(tree: &mut CurrentTreeIndex, doc: &LayoutDocument, id: UiNodeId) -> Weight {
            let node = &doc.nodes[&id];
            let own = Weight::measure(node);
            let mut subtree = own;
            for link in &node.children {
                subtree = subtree
                    .plus(visit(tree, doc, link.child))
                    .plus(Weight::edge(*link));
            }
            tree.weights = tree
                .weights
                .inserted(
                    id,
                    NodeWeights {
                        own,
                        subtree,
                        shape: cell_ui_eui::lowering::authoring_input_shape(node, None)
                            .expect("bounded opening fields"),
                    },
                )
                .0;
            subtree
        }
        visit(self, doc, doc.root);
    }
    pub(crate) fn subtree_members(&self, id: UiNodeId) -> usize {
        self.weights.get(&id).map_or(0, |w| w.subtree.nodes)
    }
    pub(crate) fn shell_native_upper(&self, id: UiNodeId) -> Option<u64> {
        self.weights
            .get(&id)
            .map(|w| (w.own.native + std::mem::size_of::<UiLayoutNode>() + 96) as u64)
    }
    pub(crate) fn retirement_image_shape(
        &self,
        id: UiNodeId,
    ) -> Result<ImageShape, ProjectCommandError> {
        let weight = self
            .weights
            .get(&id)
            .ok_or_else(|| invalid("missing UI subtree"))?
            .subtree;
        if weight.mounts != 0 {
            return Err(ProjectCommandError::new(
                cell_project::ProjectErrorCode::Unsupported,
                "resource retirement requires the resource transaction",
            ));
        }
        let incoming = self
            .placement(id)
            .ok_or_else(|| invalid("cannot retire UI root"))?;
        weight
            .images
            .checked_add(Weight::edge(incoming.link).images)
    }
    fn adjust(&mut self, mut parent: Option<UiNodeId>, subtract: Weight, add: Weight) {
        if subtract.images.records == 0 && add.images.records == 0 {
            return;
        }
        while let Some(id) = parent {
            let mut w = self.weights.get(&id).copied().unwrap_or_default();
            w.subtree = w.subtree.minus(subtract).plus(add);
            self.weights = self.weights.inserted(id, w).0;
            parent = self.parent(id);
        }
    }
    pub(super) fn transfer(&mut self, e: EdgePlacement, attach: bool) {
        let weight = self
            .weights
            .get(&e.link.child)
            .map_or(Weight::default(), |w| w.subtree)
            .plus(Weight::edge(e.link));
        if attach {
            self.adjust(Some(e.parent), Weight::default(), weight)
        } else {
            self.adjust(Some(e.parent), weight, Weight::default())
        }
    }
    pub(crate) fn replace_fields(
        &mut self,
        old: Option<&UiLayoutNode>,
        new: Option<&UiLayoutNode>,
    ) -> Result<(), ProjectCommandError> {
        let id = new
            .or(old)
            .ok_or_else(|| invalid("empty UI field change"))?
            .id;
        let previous = self.weights.get(&id).copied().unwrap_or_default();
        let mut own = new.map_or_else(Weight::default, Weight::measure);
        if new.is_some() {
            own.owned = own.native + std::mem::size_of::<UiLayoutNode>() + 96;
        }
        if self
            .parents
            .get(&id)
            .is_some_and(|p| p.projection.is_some())
        {
            self.projected_payload = self.projected_payload - previous.own.native + own.native;
        }
        // Install membership only once the stable link operations are finished.
        // During a compound birth the empty parent can already have descendants.
        let subtree = previous.subtree.minus(previous.own).plus(own);
        self.weights = if new.is_some() {
            self.weights
                .inserted(
                    id,
                    NodeWeights {
                        own,
                        subtree,
                        shape: cell_ui_eui::lowering::authoring_input_shape(
                            new.expect("live fields"),
                            None,
                        )
                        .ok_or_else(|| budget("UI field shape overflow"))?,
                    },
                )
                .0
        } else {
            self.weights.removed(&id).0
        };
        self.adjust(self.parent(id), previous.own, own);
        self.invalidate_node(id);
        Ok(())
    }
}

impl UiOwningWorking {
    pub(crate) fn opening_row_native(n: &UiLayoutNode) -> u64 {
        (Weight::measure(n).native
            + std::mem::size_of::<UiLayoutNode>()
            + n.children.capacity() * std::mem::size_of::<ChildLink>()) as u64
    }
}

impl CurrentTreeIndex {
    /// A fragment ID might coincide with a live one. Its fields always come
    /// from the paid fragment, never from a lookup in the destination.
    pub(crate) fn copy_fields(
        &self,
        node: &UiLayoutNode,
        fragment: bool,
    ) -> Result<(ImageShape, eui::declarative::AuthoringInputShape), ProjectCommandError> {
        if node.resource_instance.is_some() {
            return Err(ProjectCommandError::new(
                cell_project::ProjectErrorCode::Unsupported,
                "copying a resource instance requires a resource transaction",
            ));
        }
        if fragment {
            return Ok((
                Weight::measure(node).images,
                cell_ui_eui::lowering::authoring_input_shape(node, None)
                    .ok_or_else(|| budget("UI fragment shape overflow"))?,
            ));
        }
        let w = self
            .weights
            .get(&node.id)
            .ok_or_else(|| invalid("missing UI copy member"))?;
        Ok((w.own.images, w.shape))
    }
}
