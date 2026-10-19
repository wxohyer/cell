//! Static frozen UI resource composition; the Composite remains the installer.
use super::super::resource_proxy::{UiResourceProxyLease, UiResourceProxyView};
use super::*;
use cell_ui::{UiConstructorProperty, UiInstanceId};

#[derive(Clone, Debug, PartialEq)]
pub struct RuntimeUiStaticChildPlan {
    pub node: UiNodeId,
    pub instance: UiInstanceId,
    pub key: FrozenAssetKey,
    pub properties: BTreeMap<blueprint_definition::ExportId, UiConstructorProperty>,
    pub contents: Vec<cell_ui::ChildLink>,
    pub overrides: BTreeMap<blueprint_definition::VariableId, Value>,
}
pub(super) struct ContentMount {
    pub caller: OwnerHandle,
    pub resource_owner: OwnerHandle,
    pub root: UiNodeId,
    pub host_view: UiNodeId,
    pub generation: u64,
    pub view: UiResourceProxyView,
}
pub(super) struct InternalMount {
    pub parent: OwnerHandle,
    pub node: UiNodeId,
    pub instance: UiInstanceId,
    pub generation: u64,
    pub view: UiResourceProxyView,
}
impl RuntimeUiHost {
    pub fn public_slot_declarations(
        &self,
        owner: OwnerHandle,
    ) -> Result<(FrozenResourceRef, Vec<cell_id::CellId>)> {
        let record = self.record(owner)?;
        let source = frozen_reference(&self.input.frozen, record.key.asset, record.key.pinned)
            .map_err(|e| RuntimeUiHostError::Runtime(e.to_string()))?;
        Ok((
            source,
            record
                .driver
                .public_slots()
                .keys()
                .map(|id| id.into_raw())
                .collect(),
        ))
    }
    pub fn bind_public_slots(
        &mut self,
        owner: OwnerHandle,
        handles: &[RuntimePublicSlotHandle],
    ) -> Result<()> {
        let (source, ids) = self.public_slot_declarations(owner)?;
        if handles.len() != ids.len()
            || handles.iter().any(|h| {
                h.owner != owner
                    || h.resource != source
                    || h.generation != 1
                    || !ids.contains(&h.slot)
            })
        {
            return Err(RuntimeUiHostError::InvalidHandle);
        }
        let mut mapped = BTreeMap::new();
        for handle in handles {
            if mapped
                .insert(cell_ui::UiPublicSlotId::from_raw(handle.slot), *handle)
                .is_some()
            {
                return Err(RuntimeUiHostError::InvalidHandle);
            }
        }
        let record = self.record_mut(owner)?;
        if !record.public_slots.is_empty() {
            return Err(RuntimeUiHostError::InvalidHandle);
        }
        record.public_slots = mapped;
        Ok(())
    }
    pub fn static_child_plans(&self, parent: OwnerHandle) -> Result<Vec<RuntimeUiStaticChildPlan>> {
        let record = self.record(parent)?;
        if record.children_prepared {
            return Ok(Vec::new());
        }
        record
            .driver
            .resource_mounts()
            .iter()
            .map(|plan| {
                let resource = plan.resource;
                let key = self.resource_key(resource)?;
                Ok(RuntimeUiStaticChildPlan {
                    node: plan.node,
                    instance: plan.instance,
                    key,
                    properties: plan.properties.clone(),
                    contents: plan.contents.clone(),
                    overrides: self
                        .input
                        .constructor_overrides
                        .get(&(record.key, plan.instance))
                        .cloned()
                        .ok_or_else(|| {
                            RuntimeUiHostError::Driver(
                                "compiled UI constructor initializer is missing".into(),
                            )
                        })?,
                })
            })
            .collect()
    }
    pub fn stage_static_child(
        &mut self,
        child: OwnerHandle,
        parent: OwnerHandle,
        plan: &RuntimeUiStaticChildPlan,
    ) -> Result<()> {
        if child.run != parent.run
            || self.ui.contains_key(&child)
            || self.staged_children.contains_key(&child)
            || self
                .owners
                .get(&child)
                .is_some_and(|meta| meta.kind != OwnerKind::Ui || meta.parent != Some(parent))
            || !self
                .static_child_plans(parent)?
                .iter()
                .any(|actual| actual == plan)
        {
            return Err(RuntimeUiHostError::InvalidHandle);
        }
        let mut ancestor = Some(parent);
        let mut depth = 0usize;
        while let Some(owner) = ancestor {
            depth += 1;
            if depth > self.limits.depth {
                return Err(RuntimeUiHostError::Budget);
            }
            let record = self.record(owner)?;
            if record.key == plan.key {
                return Err(RuntimeUiHostError::Driver(
                    "UI resource composition cycle".into(),
                ));
            }
            ancestor = record.internal_mount.as_ref().map(|mount| mount.parent);
        }
        if self
            .staged_children
            .values()
            .any(|(owner, old)| *owner == parent && old.node == plan.node)
        {
            return Err(RuntimeUiHostError::RegionBusy);
        }
        self.staged_children.insert(child, (parent, plan.clone()));
        Ok(())
    }
    pub(super) fn mount_static_child_record(
        &mut self,
        child: OwnerHandle,
        parent: OwnerHandle,
        plan: &RuntimeUiStaticChildPlan,
    ) -> Result<()> {
        let view = self
            .record(parent)?
            .driver
            .resource_proxy(plan.node)
            .ok_or(RuntimeUiHostError::InvalidHandle)?;
        let geometry = view.geometry();
        let child_record = self.record_mut(child)?;
        if child_record.region.is_some()
            || child_record.internal_mount.is_some()
            || child_record.close_pending
        {
            return Err(RuntimeUiHostError::InvalidHandle);
        }
        child_record
            .driver
            .set_input_gate(RuntimeInputGate::Running)
            .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?;
        let max = Vec2::new(4096., 4096.);
        let preferred = child_record.driver.preferred_size(max);
        let size = if geometry.bounds.width() > 0. && geometry.bounds.height() > 0. {
            geometry.bounds.size()
        } else {
            preferred
        };
        let frame = child_record
            .driver
            .arrange(size)
            .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?;
        let generation = 1;
        let namespace = eui::virtual_semantics_id(
            *child.owner.as_raw().as_uuid(),
            &format!("UI resource {child:?}"),
        );
        view.publish(
            UiResourceProxyLease {
                namespace,
                mount_generation: generation,
                input: child_record.driver.input_lease(),
            },
            preferred,
            frame.frame.mesh,
            child_record.driver.scene().semantics_tree(),
            child_record.driver.paint_revision(),
        )
        .map_err(|e| RuntimeUiHostError::Driver(e.into()))?;
        child_record.internal_mount = Some(InternalMount {
            parent,
            node: plan.node,
            instance: plan.instance,
            generation,
            view,
        });
        child_record.mount_pending = false;
        let mut contents = Vec::new();
        let mut mounts = Vec::new();
        for link in &plan.contents {
            let slot = link.public_slot.ok_or(RuntimeUiHostError::InvalidHandle)?;
            if self.record(parent)?.driver.view_for_node(link.child) != Some(link.child) {
                return Err(RuntimeUiHostError::InvalidHandle);
            }
            let view = UiResourceProxyView::default();
            let preferred = self
                .record(parent)?
                .driver
                .preferred_view_size(link.child, max)
                .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?;
            let frame = self
                .record_mut(parent)?
                .driver
                .arrange_view(link.child, preferred)
                .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?;
            view.publish(
                UiResourceProxyLease {
                    namespace: eui::virtual_semantics_id(
                        *parent.owner.as_raw().as_uuid(),
                        &format!("UI caller content {parent:?} {}", link.child),
                    ),
                    mount_generation: 1,
                    input: self
                        .record(parent)?
                        .driver
                        .view_lease(link.child)
                        .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?,
                },
                preferred,
                frame.frame.mesh,
                self.record(parent)?
                    .driver
                    .view_scene(link.child)
                    .and_then(|scene| scene.semantics_tree()),
                self.record(parent)?.driver.paint_revision(),
            )
            .map_err(|e| RuntimeUiHostError::Driver(e.into()))?;
            contents.push((slot, *link, view.clone()));
            mounts.push(ContentMount {
                caller: parent,
                resource_owner: child,
                root: link.child,
                host_view: self
                    .record(child)?
                    .driver
                    .view_for_node(self.record(child)?.driver.public_slots()[&slot].target)
                    .ok_or(RuntimeUiHostError::InvalidHandle)?,
                generation: 1,
                view,
            });
        }
        self.record_mut(child)?
            .driver
            .install_slot_contents(&contents)
            .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?;
        for mount in mounts {
            if self
                .content_mounts
                .insert((child, mount.root), mount)
                .is_some()
            {
                return Err(RuntimeUiHostError::InvalidHandle);
            }
        }
        Ok(())
    }
    pub fn children_ready(&mut self, parent: OwnerHandle) -> Result<()> {
        for plan in self.static_child_plans(parent)? {
            if !self.ui.values().any(|record| {
                record.key == plan.key
                    && record.internal_mount.as_ref().is_some_and(|mount| {
                        mount.parent == parent
                            && mount.node == plan.node
                            && mount.instance == plan.instance
                    })
            }) {
                return Err(RuntimeUiHostError::NotReady);
            }
        }
        self.record_mut(parent)?.children_prepared = true;
        Ok(())
    }
}
