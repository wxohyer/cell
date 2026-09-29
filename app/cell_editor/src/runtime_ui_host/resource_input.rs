//! A single broker across resource owners and caller-owned Slot views. Hit testing
//! uses the real retained router; no rectangles compete with its overlay ordering.
use super::*;
use math::Rect;
use ui_editor_frontend::resource_proxy::{
    UiResourceProxyIntentKind, UiResourceProxyLease, UiResourceProxyView,
};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Target {
    pub(super) owner: OwnerHandle,
    pub(super) view: UiNodeId,
}
impl RuntimeUiHost {
    pub(super) fn retire_internal_capture(
        &mut self,
        mut predicate: impl FnMut(OwnerHandle, RuntimeUiInputLease) -> bool,
    ) {
        let roots = self
            .internal_capture
            .iter()
            .filter_map(|(root, lease)| predicate(*root, *lease).then_some(*root))
            .collect::<Vec<_>>();
        for root in roots {
            self.internal_capture.remove(&root);
            self.invalidated_captures.insert(root);
        }
    }
    pub(super) fn main_target(&self, owner: OwnerHandle) -> Result<Target> {
        Ok(Target {
            owner,
            view: self.record(owner)?.driver.main_view(),
        })
    }
    pub(super) fn current_target(&self, owner: OwnerHandle) -> Result<Target> {
        Ok(Target {
            owner,
            view: self.record(owner)?.driver.current_view(),
        })
    }
    pub fn root_region_owner(&self, owner: OwnerHandle) -> Result<OwnerHandle> {
        let mut current = owner;
        for _ in 0..=self.limits.depth {
            let record = self.record(current)?;
            if record.region.is_some() {
                return Ok(current);
            }
            current = record
                .internal_mount
                .as_ref()
                .ok_or(RuntimeUiHostError::NotReady)?
                .parent;
        }
        Err(RuntimeUiHostError::Budget)
    }
    pub fn effective_focused_owner(&self, root: OwnerHandle) -> Option<OwnerHandle> {
        self.focused_leaf
            .get(&root)
            .copied()
            .filter(|owner| self.ui.contains_key(owner))
    }
    /// Parent-region-local geometry, including caller content view placement.
    pub fn mount_rect(&self, owner: OwnerHandle) -> Result<Rect> {
        self.target_rect(self.main_target(owner)?, 0)
    }
    pub fn focused_mount_rect(&self, owner: OwnerHandle) -> Result<Rect> {
        self.target_rect(self.current_target(owner)?, 0)
    }
    pub(super) fn target_rect(&self, target: Target, depth: usize) -> Result<Rect> {
        if depth > self.limits.depth {
            return Err(RuntimeUiHostError::Budget);
        }
        let record = self.record(target.owner)?;
        let size = record
            .driver
            .view_size(target.view)
            .ok_or(RuntimeUiHostError::InvalidHandle)?;
        let offset = if target.view != record.driver.main_view() {
            let mount = self
                .content_mounts
                .values()
                .find(|m| m.caller == target.owner && m.root == target.view)
                .ok_or(RuntimeUiHostError::NotReady)?;
            let proxy = mount.view.widget_id().ok_or(RuntimeUiHostError::NotReady)?;
            let bounds = self
                .record(mount.resource_owner)?
                .driver
                .proxy_geometry(mount.host_view, proxy)
                .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?
                .ok_or(RuntimeUiHostError::NotReady)?
                .0;
            self.target_rect(
                Target {
                    owner: mount.resource_owner,
                    view: mount.host_view,
                },
                depth + 1,
            )?
            .min + bounds.min
        } else if let Some(mount) = &record.internal_mount {
            let parent_view = self
                .record(mount.parent)?
                .driver
                .view_for_node(mount.node)
                .ok_or(RuntimeUiHostError::InvalidHandle)?;
            let proxy = mount.view.widget_id().ok_or(RuntimeUiHostError::NotReady)?;
            let bounds = self
                .record(mount.parent)?
                .driver
                .proxy_geometry(parent_view, proxy)
                .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?
                .ok_or(RuntimeUiHostError::NotReady)?
                .0;
            self.target_rect(
                Target {
                    owner: mount.parent,
                    view: parent_view,
                },
                depth + 1,
            )?
            .min + bounds.min
        } else if record.region.is_some() {
            Vec2::ZERO
        } else {
            return Err(RuntimeUiHostError::NotReady);
        };
        Ok(Rect::from_min_max(offset, offset + size))
    }
    pub(super) fn target_clip(&self, target: Target, depth: usize) -> Result<Rect> {
        if depth > self.limits.depth {
            return Err(RuntimeUiHostError::Budget);
        }
        let rect = self.target_rect(target, 0)?;
        let record = self.record(target.owner)?;
        let parent = if target.view != record.driver.main_view() {
            let mount = self
                .content_mounts
                .values()
                .find(|m| m.caller == target.owner && m.root == target.view)
                .ok_or(RuntimeUiHostError::NotReady)?;
            Some((
                Target {
                    owner: mount.resource_owner,
                    view: mount.host_view,
                },
                mount.view.widget_id().ok_or(RuntimeUiHostError::NotReady)?,
            ))
        } else if let Some(mount) = &record.internal_mount {
            let root = self
                .record(mount.parent)?
                .driver
                .view_for_node(mount.node)
                .ok_or(RuntimeUiHostError::InvalidHandle)?;
            Some((
                Target {
                    owner: mount.parent,
                    view: root,
                },
                mount.view.widget_id().ok_or(RuntimeUiHostError::NotReady)?,
            ))
        } else {
            None
        };
        let Some((parent, proxy)) = parent else {
            return Ok(rect);
        };
        let origin = self.target_rect(parent, 0)?.min;
        let (bounds, clip, visible, enabled) = self
            .record(parent.owner)?
            .driver
            .proxy_geometry(parent.view, proxy)
            .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?
            .ok_or(RuntimeUiHostError::NotReady)?;
        if !visible || !enabled {
            return Ok(Rect::from_min_max(rect.min, rect.min));
        }
        let parent_clip = self.target_clip(parent, depth + 1)?;
        let min = Vec2::new(
            rect.min
                .x
                .max(clip.min.x + origin.x)
                .max(bounds.min.x + origin.x)
                .max(parent_clip.min.x),
            rect.min
                .y
                .max(clip.min.y + origin.y)
                .max(bounds.min.y + origin.y)
                .max(parent_clip.min.y),
        );
        let max = Vec2::new(
            rect.max
                .x
                .min(clip.max.x + origin.x)
                .min(bounds.max.x + origin.x)
                .min(parent_clip.max.x)
                .max(min.x),
            rect.max
                .y
                .min(clip.max.y + origin.y)
                .min(bounds.max.y + origin.y)
                .min(parent_clip.max.y)
                .max(min.y),
        );
        Ok(Rect::from_min_max(min, max))
    }
    pub(super) fn focus_leaf(&mut self, root: OwnerHandle, leaf: Option<Target>) -> Result<()> {
        if let Some(old) = self.focused_leaf.get(&root).copied() {
            if leaf.is_none_or(|leaf| leaf.owner != old) {
                self.record_mut(old)?
                    .driver
                    .set_host_focus(false)
                    .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?;
            }
        }
        if let Some(leaf) = leaf {
            if self.root_region_owner(leaf.owner)? != root {
                return Err(RuntimeUiHostError::InvalidHandle);
            }
            let driver = &mut self.record_mut(leaf.owner)?.driver;
            driver
                .focus_view(leaf.view)
                .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?;
            driver
                .set_host_focus(true)
                .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?;
            self.focused_leaf.insert(root, leaf.owner);
        } else {
            self.focused_leaf.remove(&root);
        }
        Ok(())
    }
    fn mount_parent_target(&self, target: Target) -> Result<Option<Target>> {
        let record = self.record(target.owner)?;
        if target.view != record.driver.main_view() {
            let mount = self
                .content_mounts
                .values()
                .find(|mount| mount.caller == target.owner && mount.root == target.view)
                .ok_or(RuntimeUiHostError::NotReady)?;
            Ok(Some(Target {
                owner: mount.resource_owner,
                view: mount.host_view,
            }))
        } else if let Some(mount) = &record.internal_mount {
            Ok(Some(Target {
                owner: mount.parent,
                view: self
                    .record(mount.parent)?
                    .driver
                    .view_for_node(mount.node)
                    .ok_or(RuntimeUiHostError::InvalidHandle)?,
            }))
        } else {
            Ok(None)
        }
    }
    fn child_at(&self, root: OwnerHandle, point: Vec2) -> Result<Target> {
        let mut target = self.main_target(root)?;
        for _ in 0..=self.limits.depth {
            let rect = self.target_rect(target, 0)?;
            let Some(hit) = self
                .record(target.owner)?
                .driver
                .view_scene(target.view)
                .and_then(|scene| scene.hit_test_widget(point - rect.min))
            else {
                return Ok(target);
            };
            if let Some(child) = self.ui.iter().find_map(|(owner, record)| {
                let mount = record.internal_mount.as_ref()?;
                (mount.parent == target.owner
                    && !record.close_pending
                    && mount.view.widget_id() == Some(hit)
                    && self
                        .record(target.owner)
                        .ok()?
                        .driver
                        .view_for_node(mount.node)
                        == Some(target.view))
                .then_some(*owner)
            }) {
                target = self.main_target(child)?;
                continue;
            }
            if let Some(mount) = self.content_mounts.values().find(|m| {
                m.resource_owner == target.owner
                    && m.host_view == target.view
                    && m.view.widget_id() == Some(hit)
            }) {
                target = Target {
                    owner: mount.caller,
                    view: mount.root,
                };
                continue;
            }
            return Ok(target);
        }
        Err(RuntimeUiHostError::Budget)
    }
    pub fn composed_needs_frame(&self) -> bool {
        !self.deferred_frames.is_empty()
            || self.ui.values().any(|r| r.driver.any_view_needs_frame())
    }
    fn retain_aux_frame(&mut self, target: Target, frame: RuntimeUiFrame) -> Result<()> {
        if frame.events.is_empty()
            && frame.frame.clipboard_requests.is_empty()
            && frame.frame.clipboard_reports.is_empty()
            && frame.frame.clipboard_text.is_none()
        {
            return Ok(());
        }
        if self.deferred_frames.len() >= self.limits.pending {
            return Err(RuntimeUiHostError::Budget);
        }
        self.deferred_frames.push_back((target.owner, frame));
        Ok(())
    }
    pub(super) fn refresh_resource_views(&mut self, root: OwnerHandle) -> Result<()> {
        for _ in 0..8 {
            if !self.refresh_view(self.main_target(root)?, 0)? {
                return Ok(());
            }
        }
        Err(RuntimeUiHostError::Driver(
            "UI resource layout did not converge within 8 passes".into(),
        ))
    }
    fn publish_view(
        &self,
        target: Target,
        view: &UiResourceProxyView,
        generation: u64,
    ) -> Result<()> {
        let driver = &self.record(target.owner)?.driver;
        view.publish(
            UiResourceProxyLease {
                namespace: eui::virtual_semantics_id(
                    *target.owner.owner.as_raw().as_uuid(),
                    &format!("UI mounted view {:?} {}", target.owner, target.view),
                ),
                mount_generation: generation,
                input: driver
                    .view_lease(target.view)
                    .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?,
            },
            driver
                .preferred_view_size(target.view, Vec2::new(4096., 4096.))
                .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?,
            driver.view_mesh(target.view).unwrap_or_default(),
            driver
                .view_scene(target.view)
                .and_then(|scene| scene.semantics_tree()),
            driver.view_paint_revision(target.view),
        )
        .map_err(|e| RuntimeUiHostError::Driver(e.into()))
    }
    fn refresh_view(&mut self, target: Target, depth: usize) -> Result<bool> {
        if depth > self.limits.depth {
            return Err(RuntimeUiHostError::Budget);
        }
        let resources = self
            .ui
            .iter()
            .filter_map(|(owner, record)| {
                record
                    .internal_mount
                    .as_ref()
                    .filter(|m| {
                        m.parent == target.owner
                            && !record.close_pending
                            && self
                                .record(target.owner)
                                .ok()
                                .and_then(|r| r.driver.view_for_node(m.node))
                                == Some(target.view)
                    })
                    .map(|m| (*owner, m.view.clone(), m.generation))
            })
            .collect::<Vec<_>>();
        let contents = self
            .content_mounts
            .iter()
            .filter(|(_, m)| m.resource_owner == target.owner && m.host_view == target.view)
            .map(|(key, m)| {
                (
                    *key,
                    Target {
                        owner: m.caller,
                        view: m.root,
                    },
                    m.view.clone(),
                    m.generation,
                )
            })
            .collect::<Vec<_>>();
        let mut changed = false;
        for (owner, view, generation) in &resources {
            let proxy = view.widget_id().ok_or(RuntimeUiHostError::NotReady)?;
            let display = self
                .record(target.owner)?
                .driver
                .proxy_geometry(target.view, proxy)
                .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?;
            if view.update_display_geometry(display) {
                self.record_mut(*owner)?
                    .internal_mount
                    .as_mut()
                    .unwrap()
                    .generation = generation
                    .checked_add(1)
                    .ok_or(RuntimeUiHostError::Budget)?;
                self.retire_internal_capture(|_, lease| lease.owner == *owner);
            }

            let child = self.main_target(*owner)?;
            let size = view.geometry().bounds.size();
            if self.record(*owner)?.driver.view_size(child.view) != Some(size) {
                let frame = self
                    .record_mut(*owner)?
                    .driver
                    .arrange_view(child.view, size)
                    .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?;
                self.retain_aux_frame(child, frame)?;
                self.record_mut(*owner)?
                    .internal_mount
                    .as_mut()
                    .unwrap()
                    .generation = generation
                    .checked_add(1)
                    .ok_or(RuntimeUiHostError::Budget)?;
                self.retire_internal_capture(|_, lease| lease.owner == *owner);
                changed = true;
            }
            changed |= self.refresh_view(child, depth + 1)?;
            self.publish_view(
                child,
                view,
                self.record(*owner)?
                    .internal_mount
                    .as_ref()
                    .unwrap()
                    .generation,
            )?;
        }
        for (key, child, view, generation) in &contents {
            let proxy = view.widget_id().ok_or(RuntimeUiHostError::NotReady)?;
            let display = self
                .record(target.owner)?
                .driver
                .proxy_geometry(target.view, proxy)
                .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?;
            if view.update_display_geometry(display) {
                self.content_mounts.get_mut(key).unwrap().generation = generation
                    .checked_add(1)
                    .ok_or(RuntimeUiHostError::Budget)?;
                self.retire_internal_capture(|_, lease| {
                    lease.owner == child.owner && lease.driver.view() == child.view
                });
            }
            let size = view.geometry().bounds.size();
            if self.record(child.owner)?.driver.view_size(child.view) != Some(size) {
                let frame = self
                    .record_mut(child.owner)?
                    .driver
                    .arrange_view(child.view, size)
                    .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?;
                self.retain_aux_frame(*child, frame)?;
                self.content_mounts.get_mut(key).unwrap().generation = generation
                    .checked_add(1)
                    .ok_or(RuntimeUiHostError::Budget)?;
                self.retire_internal_capture(|_, lease| {
                    lease.owner == child.owner && lease.driver.view() == child.view
                });
                changed = true;
            }
            changed |= self.refresh_view(*child, depth + 1)?;
            self.publish_view(*child, view, self.content_mounts[key].generation)?;
        }
        if self
            .record(target.owner)?
            .driver
            .view_needs_frame(target.view)
        {
            let pointer = self
                .last_pointers
                .get(&(target.owner, target.view))
                .copied();
            let frame = self
                .record_mut(target.owner)?
                .driver
                .refresh_view(target.view, pointer)
                .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?;
            self.retain_aux_frame(target, frame)?;
        }
        changed |= resources.iter().any(|(owner, view, _)| {
            self.record(*owner).is_ok_and(|r| {
                r.driver.view_size(r.driver.main_view()) != Some(view.geometry().bounds.size())
            })
        });
        changed |= contents.iter().any(|(_, child, view, _)| {
            self.record(child.owner).is_ok_and(|r| {
                r.driver.view_size(child.view) != Some(view.geometry().bounds.size())
            })
        });
        Ok(changed)
    }
    pub(super) fn update_composed_input(
        &mut self,
        session: &mut RunSession,
        size: Vec2,
        mut input: UiInput,
        mut event: Option<UiEventKind>,
        lease: RuntimeUiInputLease,
    ) -> Result<RuntimeUiFrame> {
        let delta_seconds = if input.delta_seconds.is_finite() && input.delta_seconds >= 0. {
            input.delta_seconds
        } else {
            0.
        };
        let record = self.record(lease.owner)?;
        if record.close_pending
            || record.mount_generation() != Some(lease.region_generation)
            || lease.driver != record.driver.input_lease()
        {
            return Err(RuntimeUiHostError::InvalidHandle);
        }
        let root = self.root_region_owner(lease.owner)?;
        if root != lease.owner {
            return self.update_driver_input(session, size, input, event, lease, false);
        }
        self.refresh_resource_views(root)?;
        if let Some(UiEventKind::FocusNavigation(direction)) = event.as_ref() {
            if input.window_focused == Some(false) {
                return Err(RuntimeUiHostError::NotReady);
            }
            return self.navigate_resource_focus(session, root, *direction);
        }
        if input.window_focused == Some(false) {
            self.focus_leaf(root, None)?;
            self.internal_capture.remove(&root);
        }
        let point = match &event {
            Some(UiEventKind::Pointer(p)) => Some(p.position),
            Some(UiEventKind::Wheel(w)) => Some(w.position),
            Some(_) => None,
            None if input.activate || input.cancel || input.text_edit.is_some() => None,
            None => input.pointer.map(|p| p.position),
        };
        let wheel = match &event {
            Some(UiEventKind::Wheel(wheel)) => Some((wheel.position, wheel.delta)),
            _ if input.scroll_delta.length_squared() > f32::EPSILON => {
                point.map(|point| (point, input.scroll_delta))
            }
            _ => None,
        };
        let capture = self.internal_capture.get(&root).copied();
        if capture.is_some_and(|old| self.input_lease(old.owner).ok() != Some(old)) {
            self.internal_capture.remove(&root);
            return Err(RuntimeUiHostError::InvalidHandle);
        }
        let down = matches!(&event,Some(UiEventKind::Pointer(p))if p.kind==eui::PointerEventKind::Down)
            || input.pointer_pressed;
        if down {
            self.invalidated_captures.remove(&root);
        } else if point.is_some() && self.invalidated_captures.contains(&root) {
            return Err(RuntimeUiHostError::InvalidHandle);
        }
        let target = if let Some(capture) = capture {
            Target {
                owner: capture.owner,
                view: capture.driver.view(),
            }
        } else if let Some(point) = point {
            self.child_at(root, point)?
        } else if let Some(owner) = self.effective_focused_owner(root) {
            self.current_target(owner)?
        } else {
            self.main_target(root)?
        };
        if (down
            || (input.window_focused == Some(true) && self.effective_focused_owner(root).is_none()))
            && input.window_focused != Some(false)
        {
            self.focus_leaf(root, Some(target))?;
        }
        let rect = self.target_rect(target, 0)?;
        if let Some(pointer) = input.pointer.as_mut() {
            pointer.position -= rect.min;
        }
        match event.as_mut() {
            Some(UiEventKind::Pointer(p)) => p.position -= rect.min,
            Some(UiEventKind::Wheel(w)) => w.position -= rect.min,
            _ => {}
        }
        if let Some(mut pointer) = input.pointer {
            pointer.released = false;
            self.last_pointers
                .insert((target.owner, target.view), pointer);
        }
        let release = matches!(&event,Some(UiEventKind::Pointer(p))if matches!(p.kind,eui::PointerEventKind::Up|eui::PointerEventKind::Cancel))
            || input.pointer.is_some_and(|p| p.released);
        let actual_focus = self.effective_focused_owner(root) == Some(target.owner)
            && self.record(target.owner)?.driver.current_view() == target.view;
        let pointer_only = !actual_focus
            && (point.is_some()
                && (event.as_ref().is_none_or(|event| {
                    matches!(event, UiEventKind::Pointer(_) | UiEventKind::Wheel(_))
                })));
        if pointer_only {
            input.window_focused = Some(input.window_focused.unwrap_or_else(|| {
                self.effective_focused_owner(root)
                    .and_then(|owner| self.ui.get(&owner))
                    .is_some_and(|record| record.driver.scene().is_window_focused())
            }));
        } else if !actual_focus {
            input.window_focused = Some(false);
        }
        let target_lease = RuntimeUiInputLease {
            owner: target.owner,
            region_generation: self
                .record(target.owner)?
                .mount_generation()
                .ok_or(RuntimeUiHostError::NotReady)?,
            driver: self
                .record(target.owner)?
                .driver
                .view_lease(target.view)
                .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?,
        };
        let pointer_window_focus = input.window_focused;
        let mut result = self.update_driver_input(
            session,
            if target == self.main_target(root)? {
                size
            } else {
                rect.size()
            },
            input,
            event,
            target_lease,
            pointer_only,
        )?;
        if let Some((point, delta)) = wheel {
            let mut current = target;
            for _ in 0..=self.limits.depth {
                if result.frame.wheel_consumed {
                    break;
                }
                let Some(parent) = self.mount_parent_target(current)? else {
                    break;
                };
                let rect = self.target_rect(parent, 0)?;
                let frame = self.update_driver_input(
                    session,
                    rect.size(),
                    UiInput {
                        pointer: Some(eui::PointerState {
                            position: point - rect.min,
                            pressed: false,
                            released: false,
                        }),
                        scroll_delta: delta,
                        window_focused: pointer_window_focus,
                        ..Default::default()
                    },
                    None,
                    RuntimeUiInputLease {
                        owner: parent.owner,
                        region_generation: self
                            .record(parent.owner)?
                            .mount_generation()
                            .ok_or(RuntimeUiHostError::NotReady)?,
                        driver: self
                            .record(parent.owner)?
                            .driver
                            .view_lease(parent.view)
                            .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?,
                    },
                    true,
                )?;
                result.frame.wheel_consumed |= frame.frame.wheel_consumed;
                result.events.extend(frame.events);
                current = parent;
            }
        }
        if down {
            self.internal_capture
                .insert(root, self.input_lease(target.owner)?);
        }
        if release {
            self.internal_capture.remove(&root);
        }
        result.frame.ime_position = result.frame.ime_position.map(|p| p + rect.min);
        let mut proxies = self
            .ui
            .iter()
            .filter_map(|(owner, record)| {
                record
                    .internal_mount
                    .as_ref()
                    .map(|m| (self.main_target(*owner).unwrap(), m.view.clone()))
            })
            .collect::<Vec<_>>();
        proxies.extend(self.content_mounts.values().map(|m| {
            (
                Target {
                    owner: m.caller,
                    view: m.root,
                },
                m.view.clone(),
            )
        }));
        let input_active = self.effective_focused_owner(root).is_some();
        for _ in 0..=self.limits.depth {
            let mut handled = false;
            for (child, view) in &proxies {
                let child = *child;
                if self.root_region_owner(child.owner)? != root {
                    continue;
                }
                for intent in view.take_intents() {
                    handled = true;
                    if !input_active || !view.validates(&intent) {
                        continue;
                    }
                    match intent.kind {
                        UiResourceProxyIntentKind::Focus(focused) => {
                            if focused {
                                self.focus_leaf(root, Some(child))?;
                            } else if self.effective_focused_owner(root) == Some(child.owner)
                                && self.record(child.owner)?.driver.current_view() == child.view
                            {
                                self.focus_leaf(root, None)?;
                            }
                        }
                        UiResourceProxyIntentKind::Semantics { target, action } => {
                            self.focus_leaf(root, Some(child))?;
                            let driver = &mut self.record_mut(child.owner)?.driver;
                            let frame = driver
                                .perform_proxy_semantics(
                                    driver.viewport(),
                                    target,
                                    action,
                                    intent.lease.input,
                                )
                                .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?;
                            self.route_frame_events(session, child.owner, &frame)?;
                            let rect = self.target_rect(child, 0)?;
                            result.frame.ime_position =
                                frame.frame.ime_position.map(|p| p + rect.min);
                            result
                                .frame
                                .clipboard_requests
                                .extend(frame.frame.clipboard_requests);
                            result
                                .frame
                                .clipboard_reports
                                .extend(frame.frame.clipboard_reports);
                            result.events.extend(frame.events);
                        }
                    }
                }
            }
            if !handled {
                break;
            }
        }
        if delta_seconds > 0. {
            let mut views = self
                .ui
                .iter()
                .filter_map(|(owner, record)| {
                    (self.root_region_owner(*owner).ok() == Some(root)).then_some(Target {
                        owner: *owner,
                        view: record.driver.main_view(),
                    })
                })
                .collect::<Vec<_>>();
            views.extend(
                self.content_mounts
                    .values()
                    .filter(|m| self.root_region_owner(m.caller).ok() == Some(root))
                    .map(|m| Target {
                        owner: m.caller,
                        view: m.root,
                    }),
            );
            views.sort_by_key(|view| (view.owner, view.view));
            views.dedup();
            for view in views {
                if view == target || !self.record(view.owner)?.driver.view_needs_frame(view.view) {
                    continue;
                }
                let pointer = self.last_pointers.get(&(view.owner, view.view)).copied();
                let frame = self
                    .record_mut(view.owner)?
                    .driver
                    .advance_view(view.view, pointer, delta_seconds)
                    .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?;
                self.retain_aux_frame(view, frame)?;
            }
        }
        self.refresh_resource_views(root)?;
        if let Some(owner) = self.effective_focused_owner(root) {
            let focused = self.current_target(owner)?;
            if focused != target {
                // A pointer hovering/scrolling another mount cannot clear the
                // actual editor's candidate rectangle or platform receipts.
                let pointer = self
                    .last_pointers
                    .get(&(focused.owner, focused.view))
                    .copied();
                let frame = self
                    .record_mut(owner)?
                    .driver
                    .refresh_view(focused.view, pointer)
                    .map_err(|error| RuntimeUiHostError::Driver(error.to_string()))?;
                let offset = self.target_rect(focused, 0)?.min;
                result.frame.ime_position = frame.frame.ime_position.map(|point| point + offset);
                self.retain_aux_frame(focused, frame)?;
            }
        }
        let count = self.deferred_frames.len();
        for _ in 0..count {
            let (owner, frame) = self.deferred_frames.pop_front().unwrap();
            if !self.ui.contains_key(&owner) {
                continue;
            }
            if self.root_region_owner(owner)? != root {
                self.deferred_frames.push_back((owner, frame));
                continue;
            }
            self.route_frame_events(session, owner, &frame)?;
            if self.effective_focused_owner(root) == Some(owner) {
                result
                    .frame
                    .clipboard_requests
                    .extend(frame.frame.clipboard_requests);
                result
                    .frame
                    .clipboard_reports
                    .extend(frame.frame.clipboard_reports);
                if frame.frame.clipboard_text.is_some() {
                    result.frame.clipboard_text = frame.frame.clipboard_text;
                }
            }
            result.events.extend(frame.events);
        }
        result.frame.mesh = self.record(root)?.driver.cached_mesh();
        Ok(result)
    }
}
