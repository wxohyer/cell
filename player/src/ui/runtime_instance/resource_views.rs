//! Caller-owned builtin partitions share one state, input generation and VM owner.
use super::super::resource_proxy::{UiResourceProxy, UiResourceProxyView};
use super::*;
use cell_ui::{ChildLink, StoredDockRegion, UiPublicSlotId, UiSlotCardinality};
use cell_ui_eui::{EuiSlot, EuiSlotExt};
impl<R: Clone> RuntimeUiInstance<R> {
    /// Paint identity belongs to one physical scene; another caller partition
    /// repainting must not feed back through this view's mounted proxies.
    pub fn view_paint_revision(&self, root: UiNodeId) -> u64 {
        self.view_paint_revisions
            .get(&root)
            .copied()
            .unwrap_or_default()
    }
    pub fn view_needs_frame(&self, root: UiNodeId) -> bool {
        let Some(scene) = self.view_scene(root) else {
            return false;
        };
        if scene.needs_frame() || scene.root().is_dirty() {
            return true;
        }
        let Some(mesh) = self.view_mesh(root) else {
            return false;
        };
        let font = self.font.borrow().texture_version().mapping();
        let images = self.images.borrow().texture_version().mapping();
        mesh.font_mapping.is_some_and(|mapping| mapping != font)
            || mesh.image_mapping.is_some_and(|mapping| mapping != images)
    }
    pub fn any_view_needs_frame(&self) -> bool {
        self.view_roots()
            .into_iter()
            .any(|root| self.view_needs_frame(root))
    }
    pub fn main_scene(&self) -> &UiScene {
        if self.view_root == self.prepared.root {
            &self.built.scene
        } else {
            &self.other_views[&self.prepared.root].scene
        }
    }
    pub fn view_roots(&self) -> Vec<UiNodeId> {
        std::iter::once(self.view_root)
            .chain(self.other_views.keys().copied())
            .collect()
    }
    pub fn current_view(&self) -> UiNodeId {
        self.view_root
    }
    pub fn main_view(&self) -> UiNodeId {
        self.prepared.root
    }
    pub fn view_for_node(&self, node: UiNodeId) -> Option<UiNodeId> {
        if self.built.widgets.contains_key(&node) {
            Some(self.view_root)
        } else {
            self.other_views
                .iter()
                .find_map(|(root, view)| view.widgets.contains_key(&node).then_some(*root))
        }
    }
    pub fn view_scene(&self, root: UiNodeId) -> Option<&UiScene> {
        if root == self.view_root {
            Some(&self.built.scene)
        } else {
            self.other_views.get(&root).map(|view| &view.scene)
        }
    }
    pub fn view_mesh(&self, root: UiNodeId) -> Option<eui::SharedUiMesh> {
        if root == self.view_root {
            Some(self.cached_mesh.clone())
        } else {
            self.view_meshes.get(&root).cloned()
        }
    }
    pub fn refresh_view(
        &mut self,
        root: UiNodeId,
        pointer: Option<eui::PointerState>,
    ) -> Result<RuntimeUiFrame, LayoutError> {
        self.advance_view(root, pointer, 0.)
    }
    pub fn advance_view(
        &mut self,
        root: UiNodeId,
        pointer: Option<eui::PointerState>,
        seconds: f32,
    ) -> Result<RuntimeUiFrame, LayoutError> {
        self.with_view(root, |driver| {
            let lease = driver.input_lease();
            let composition = (
                driver.composition_origin,
                driver.pending_ime_commit,
                driver.retired_composition,
            );
            // Mounted proxies receive projections through shared cells. Notify the
            // retained scene before its idle-cache fast path can reuse old geometry.
            if driver.view_needs_frame(root) {
                driver.built.scene.notify_widget_state_change();
            }
            let result = driver.update_with_lease(
                driver.viewport,
                UiInput {
                    pointer,
                    delta_seconds: seconds,
                    ..Default::default()
                },
                None,
                driver.input_lease(),
            );
            // Rendering/animation is not an intervening user input batch. Keep
            // an empty-preedit -> Text receipt paired across projection refresh.
            if driver.input_lease() == lease {
                (
                    driver.composition_origin,
                    driver.pending_ime_commit,
                    driver.retired_composition,
                ) = composition;
            }
            result
        })
    }
    pub fn view_lease(&self, root: UiNodeId) -> Result<RuntimeInputLease, LayoutError> {
        let scene = self
            .view_scene(root)
            .ok_or_else(|| error("runtime.view", "unknown view"))?;
        Ok(RuntimeInputLease {
            instance: self.instance,
            generation: self.generation,
            source_generation: self.source_generation,
            view: root,
            focus_generation: scene.focus_generation(),
            focused: scene.focused_widget(),
        })
    }
    pub fn view_size(&self, root: UiNodeId) -> Option<Vec2> {
        self.view_scene(root)?;
        Some(if root == self.view_root {
            self.viewport
        } else {
            self.view_sizes.get(&root).copied().unwrap_or_default()
        })
    }
    fn swap_view(&mut self, root: UiNodeId) -> Result<(), LayoutError> {
        if root == self.view_root {
            return Ok(());
        }
        let next = self
            .other_views
            .remove(&root)
            .ok_or_else(|| error("runtime.view", "view is not caller-owned"))?;
        let old = std::mem::replace(&mut self.built, next);
        self.other_views.insert(self.view_root, old);
        self.view_sizes.insert(self.view_root, self.viewport);
        self.view_meshes
            .insert(self.view_root, self.cached_mesh.clone());
        self.viewport = self.view_sizes.get(&root).copied().unwrap_or_default();
        self.cached_mesh = self.view_meshes.get(&root).cloned().unwrap_or_default();
        self.view_root = root;
        Ok(())
    }
    pub(super) fn with_view<T>(
        &mut self,
        root: UiNodeId,
        operation: impl FnOnce(&mut Self) -> Result<T, LayoutError>,
    ) -> Result<T, LayoutError> {
        let old = self.view_root;
        let input_generation = self.generation;
        let composition = (
            self.composition_origin,
            self.pending_ime_commit,
            self.retired_composition,
        );
        self.swap_view(root)?;
        let result = operation(self);
        self.swap_view(old)?;
        if old != root && self.generation == input_generation {
            (
                self.composition_origin,
                self.pending_ime_commit,
                self.retired_composition,
            ) = composition;
        }
        result
    }
    pub fn focus_view(&mut self, root: UiNodeId) -> Result<(), LayoutError> {
        self.live()?;
        if self.view_root != root {
            self.set_host_focus(false)?;
            self.swap_view(root)?;
            self.retire()?;
        }
        Ok(())
    }
    pub fn update_view(
        &mut self,
        root: UiNodeId,
        size: Vec2,
        input: UiInput,
        event: Option<UiEventKind>,
        lease: RuntimeInputLease,
    ) -> Result<RuntimeUiFrame, LayoutError> {
        if lease.view() != root {
            return Err(error(
                "runtime.lease",
                "view lease differs from selected scene",
            ));
        }
        self.with_view(root, |driver| {
            driver.update_with_lease(size, input, event, lease)
        })
    }
    /// Route Host-authorized pointer input without transferring keyboard focus.
    pub fn update_pointer_view(
        &mut self,
        root: UiNodeId,
        size: Vec2,
        input: UiInput,
        event: Option<UiEventKind>,
        lease: RuntimeInputLease,
    ) -> Result<RuntimeUiFrame, LayoutError> {
        if lease.view() != root {
            return Err(error("runtime.lease", "pointer view lease differs"));
        }
        self.with_view(root, |driver| {
            driver.update_input(size, input, event, None, lease, true)
        })
    }
    /// Keyboard traversal uses an actual retained widget ID from the Host's
    /// mounted focus graph, never a private object or author ID alias.
    pub fn focus_keyboard_widget_view(
        &mut self,
        root: UiNodeId,
        widget: WidgetId,
    ) -> Result<RuntimeUiFrame, LayoutError> {
        if self.view_root != root || self.gate != RuntimeInputGate::Running {
            return Err(error("runtime.focus", "keyboard view is not active"));
        }
        if !self.built.scene.request_keyboard_focus(widget) {
            return Err(error("runtime.focus", "keyboard target has retired"));
        }
        self.update_with_lease(
            self.viewport,
            UiInput {
                window_focused: Some(true),
                ..Default::default()
            },
            None,
            self.input_lease(),
        )
    }
    pub fn arrange_view(
        &mut self,
        root: UiNodeId,
        size: Vec2,
    ) -> Result<RuntimeUiFrame, LayoutError> {
        self.with_view(root, |driver| {
            if driver.viewport != size {
                driver.source_generation = driver
                    .source_generation
                    .checked_add(1)
                    .ok_or_else(|| error("runtime.lease", "source generation exhausted"))?;
                driver.retire()?;
            }
            driver.update_with_lease(size, UiInput::default(), None, driver.input_lease())
        })
    }
    pub fn preferred_view_size(&self, root: UiNodeId, max: Vec2) -> Result<Vec2, LayoutError> {
        Ok(self
            .view_scene(root)
            .ok_or_else(|| error("runtime.view", "unknown view"))?
            .root()
            .measure(eui::LayoutConstraints::loose(max)))
    }
    /// Attach only proxies, after exact frozen Slot declarations and caller edges
    /// have been validated. Child author nodes never become caller private locals.
    pub fn install_slot_contents(
        &mut self,
        contents: &[(UiPublicSlotId, ChildLink, UiResourceProxyView)],
    ) -> Result<(), LayoutError> {
        self.live()?;
        let mut groups = BTreeMap::<UiPublicSlotId, Vec<(ChildLink, UiResourceProxyView)>>::new();
        for (slot, link, view) in contents {
            let declaration = self
                .prepared
                .public_slots
                .get(slot)
                .ok_or_else(|| error("runtime.slot", "undeclared public slot"))?;
            if link.public_slot != Some(*slot) || !declaration.layout.accepts(link.slot) {
                return Err(error(
                    "runtime.slot",
                    "caller placement differs from public contract",
                ));
            }
            groups.entry(*slot).or_default().push((*link, view.clone()));
        }
        for (slot, links) in &groups {
            if self.prepared.public_slots[slot].cardinality == UiSlotCardinality::Single
                && links.len() != 1
            {
                return Err(error(
                    "runtime.slot",
                    "single public slot needs one content",
                ));
            }
        }
        for (slot, links) in groups {
            let declaration = self.prepared.public_slots[&slot].clone();
            let root = self
                .view_for_node(declaration.target)
                .ok_or_else(|| error("runtime.slot", "public target has no builtin view"))?;
            self.with_view(root, |driver| {
                let target = driver.built.widgets[&declaration.target];
                let result = driver
                    .built
                    .scene
                    .with_widget_mut(target, |widget| -> Result<(), LayoutError> {
                        for (link, view) in links {
                            let proxy = UiResourceProxy::new_widget(view);
                            attach(
                                widget,
                                proxy,
                                link.slot.to_eui()?,
                                declaration.cardinality == UiSlotCardinality::Single,
                            )?;
                        }
                        Ok(())
                    })
                    .ok_or_else(|| error("runtime.slot", "public target disappeared"))?;
                result?;
                driver.changed_paint();
                Ok(())
            })?;
        }
        Ok(())
    }
}
fn attach(
    widget: &mut dyn eui::Widget,
    proxy: eui::WidgetRef,
    slot: EuiSlot,
    replace: bool,
) -> Result<(), LayoutError> {
    let invalid = || {
        error(
            "runtime.slot",
            "runtime container differs from frozen public contract",
        )
    };
    match slot {
        EuiSlot::Anchor(slot) => {
            let panel = widget
                .as_any_mut()
                .downcast_mut::<eui::AnchorPanel>()
                .ok_or_else(invalid)?;
            panel.add_child(proxy, slot)?;
        }
        EuiSlot::Canvas(slot) => {
            let panel = widget
                .as_any_mut()
                .downcast_mut::<eui::Canvas>()
                .ok_or_else(invalid)?;
            panel.add_child(proxy, slot)?;
        }
        EuiSlot::Overlay(slot) => {
            let panel = widget
                .as_any_mut()
                .downcast_mut::<eui::OverlayPanel>()
                .ok_or_else(invalid)?;
            panel.add_child(proxy, slot)?;
        }
        EuiSlot::Linear(slot) => {
            if let Some(panel) = widget.as_any_mut().downcast_mut::<eui::HBox>() {
                panel.add_child_with_slot(proxy, slot)?;
            } else if let Some(panel) = widget.as_any_mut().downcast_mut::<eui::VBox>() {
                panel.add_child_with_slot(proxy, slot)?;
            } else {
                return Err(invalid());
            }
        }
        EuiSlot::Wrap(slot) => {
            let panel = widget
                .as_any_mut()
                .downcast_mut::<eui::WrapBox>()
                .ok_or_else(invalid)?;
            panel.add_child_with_slot(proxy, slot)?;
        }
        EuiSlot::Grid { row, column, slot } => {
            if let Some(panel) = widget.as_any_mut().downcast_mut::<eui::GridPanel>() {
                panel.add_child_box_with_slot(proxy, row as usize, column as usize, slot)?;
            } else if let Some(panel) = widget.as_any_mut().downcast_mut::<eui::UniformGridPanel>()
            {
                panel.add_child_box_with_slot(proxy, row as usize, column as usize, slot)?;
            } else {
                return Err(invalid());
            }
        }
        EuiSlot::Dock {
            region,
            size,
            min_size,
            max_size,
            resizable,
            slot,
        } => {
            let panel = widget
                .as_any_mut()
                .downcast_mut::<eui::DockPanel>()
                .ok_or_else(invalid)?;
            if region == StoredDockRegion::Center {
                panel.set_center_widget_with_slot(proxy, slot)?;
            } else {
                let item = eui::DockItem::with_widget(proxy, size)
                    .min_size(min_size)
                    .max_size(max_size)
                    .resizable(resizable);
                let region = match region {
                    StoredDockRegion::Top => eui::DockRegion::Top,
                    StoredDockRegion::Bottom => eui::DockRegion::Bottom,
                    StoredDockRegion::Left => eui::DockRegion::Left,
                    StoredDockRegion::Right => eui::DockRegion::Right,
                    StoredDockRegion::Center => unreachable!(),
                };
                panel.set_item_with_slot(region, item, slot)?;
            }
        }
        EuiSlot::Content => {
            if !replace {
                return Err(error(
                    "runtime.slot",
                    "one-child container requires single slot",
                ));
            }
            if let Some(frame) = widget.as_any_mut().downcast_mut::<eui::FrameContainer>() {
                frame.set_content(proxy);
            } else if let Some(scroll) = widget
                .as_any_mut()
                .downcast_mut::<eui::widgets::ScrollView>()
            {
                scroll.set_content(proxy);
            } else {
                return Err(invalid());
            }
        }
    }
    Ok(())
}
