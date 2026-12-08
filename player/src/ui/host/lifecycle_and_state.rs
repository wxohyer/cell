//! RuntimeUiHost 构造、世界输入、GPU 表面计划、状态查询与资源预算校验实现。

use super::*;

impl RuntimeUiHost {
    pub fn new(
        input: Arc<PreparedRunInput>,
        registry: WidgetFactoryRegistry,
        font: SharedFontAtlas,
        images: SharedImageAtlas,
        theme: Theme,
    ) -> Self {
        Self::new_with_window_focus(input, registry, font, images, theme, true)
    }
    /// Seed only a newly constructed Host from the platform's actual focus.
    /// No existing Host/Owner can be passed here to reset an input epoch.
    pub fn new_with_window_focus(
        input: Arc<PreparedRunInput>,
        registry: WidgetFactoryRegistry,
        font: SharedFontAtlas,
        images: SharedImageAtlas,
        theme: Theme,
        initial_window_focused: bool,
    ) -> Self {
        Self::with_limits_and_window_focus(
            input,
            registry,
            font,
            images,
            theme,
            Default::default(),
            initial_window_focused,
        )
    }
    pub fn with_limits(
        input: Arc<PreparedRunInput>,
        registry: WidgetFactoryRegistry,
        font: SharedFontAtlas,
        images: SharedImageAtlas,
        theme: Theme,
        limits: RuntimeUiHostLimits,
    ) -> Self {
        Self::with_limits_and_window_focus(input, registry, font, images, theme, limits, true)
    }
    pub(super) fn with_limits_and_window_focus(
        input: Arc<PreparedRunInput>,
        registry: WidgetFactoryRegistry,
        font: SharedFontAtlas,
        images: SharedImageAtlas,
        theme: Theme,
        limits: RuntimeUiHostLimits,
        initial_window_focused: bool,
    ) -> Self {
        Self {
            plot_cursor: 0,
            input,
            preparation_error: None,
            accessibility_namespace: eui::WidgetId::new_v4(),
            canonical_accessibility_actions: VecDeque::new(),
            world_regions: BTreeMap::new(),
            world_input: Default::default(),
            canonical_region_capture: BTreeMap::new(),
            canonical_focused_region: None,
            canonical_window_focused: initial_window_focused,
            canonical_clipboard_completions: VecDeque::new(),
            registry,
            font,
            images,
            theme,
            limits,
            owners: BTreeMap::new(),
            ui: BTreeMap::new(),
            regions: ["main", "left", "right"]
                .into_iter()
                .map(|name| (name.into(), Region::default()))
                .collect(),
            pending: VecDeque::new(),
            focus_intents: VecDeque::new(),
            diagnostics: VecDeque::new(),
            logs: VecDeque::new(),
            mount_target: None,
            debug_scope: None,
            host_gate: RuntimeInputGate::Running,
            staged_children: BTreeMap::new(),
            focused_leaf: BTreeMap::new(),
            internal_capture: BTreeMap::new(),
            invalidated_captures: Default::default(),
            last_pointers: BTreeMap::new(),
            content_mounts: BTreeMap::new(),
            deferred_frames: VecDeque::new(),
        }
    }
    /// A failed author/loader preparation is a permanently rejected candidate.
    /// It can never enter an owner lifecycle or execute work using partial data.
    pub fn reject_prepared_input(&mut self, error: String) {
        self.preparation_error = Some(error);
    }
    pub fn instance_count(&self) -> usize {
        self.ui.len()
    }
    pub fn set_node_budget(&mut self, count: usize) {
        self.limits.nodes = count;
    }
    pub fn set_source_byte_budget(&mut self, bytes: usize) {
        self.limits.source_bytes = bytes;
    }
    pub fn owner_region(&self, owner: OwnerHandle) -> Result<Option<(String, u64)>> {
        Ok(self.record(owner)?.region.clone())
    }
    pub fn input_captures(&self) -> BTreeMap<OwnerHandle, RuntimeUiInputLease> {
        self.internal_capture.clone()
    }
    pub fn invalidated_capture_owners(&self) -> Vec<OwnerHandle> {
        self.invalidated_captures.iter().copied().collect()
    }
    pub fn current_debug_scope(&self) -> Option<InvocationScope> {
        self.debug_scope
    }
    pub fn current_input_gate(&self) -> RuntimeInputGate {
        self.host_gate
    }
    pub fn active_mount_target(&self) -> Option<(OwnerHandle, String)> {
        self.mount_target.clone()
    }
    pub fn mounted_content_geometry(&self) -> Vec<super::super::resource_proxy::UiResourceProxyGeometry> {
        self.content_mounts
            .values()
            .map(|mount| mount.view.geometry())
            .collect()
    }
    pub fn focus_composed_root(&mut self, owner: OwnerHandle) -> Result<()> {
        let target = self.main_target(owner)?;
        self.focus_leaf(owner, Some(target))
    }
    #[cfg(feature = "test-support")]
    #[doc(hidden)]
    pub fn inject_pending_close(
        &mut self,
        scope: InvocationScope,
        call: EffectCallId,
        owner: OwnerHandle,
    ) -> Result<()> {
        self.enqueue(Pending::Close(RuntimeUiClosePlan { scope, call, owner }))
    }
    pub fn prepare_binding_asset(
        &mut self,
        owner: OwnerHandle,
        asset: &FrozenRunAsset,
        site: BindingOwner,
    ) -> std::result::Result<Vec<OwnerLocalSource>, String> {
        if site.project != self.input.frozen.project.into_raw()
            || site.asset != asset.key.asset.into_raw()
        {
            return Err(RuntimeUiHostError::InvalidHandle.to_string());
        }
        // Materialization validates exact frozen bytes. Code identity is never
        // used as the physical UI binding owner.
        self.prepare_asset(owner, asset)?;
        let record = self.record_mut(owner).map_err(|e| e.to_string())?;
        if record.driver.binding_slot() != Some(site.slot.into_raw()) {
            return Err(RuntimeUiHostError::InvalidHandle.to_string());
        }
        record.binding_owner = Some(site);
        record.source.project = site.project;
        record.source.resource = site.asset;
        Ok(record
            .driver
            .node_ids()
            .into_iter()
            .map(|node| OwnerLocalSource {
                owner: site,
                kind: ObjectKind::UiWidget,
                object: node.into_raw(),
            })
            .collect())
    }
    pub fn bind_binding_objects(
        &mut self,
        owner: OwnerHandle,
        objects: &[(OwnerLocalSource, RuntimeObjectHandle)],
    ) -> std::result::Result<(), String> {
        let record = self.record_mut(owner).map_err(|e| e.to_string())?;
        let site = record
            .binding_owner
            .ok_or(RuntimeUiHostError::InvalidHandle.to_string())?;
        let nodes = record.driver.node_ids();
        let mut mapped = BTreeMap::new();
        for (source, handle) in objects {
            let node = UiNodeId::from_raw(source.object);
            if source.owner != site
                || source.kind != ObjectKind::UiWidget
                || handle.owner != owner
                || handle.kind != ObjectKind::UiWidget
                || !nodes.contains(&node)
                || mapped.insert(node, *handle).is_some()
            {
                return Err(RuntimeUiHostError::InvalidHandle.to_string());
            }
        }
        if mapped.len() != nodes.len() {
            return Err(RuntimeUiHostError::InvalidHandle.to_string());
        }
        record.objects = mapped;
        Ok(())
    }
    pub fn frozen_input(&self) -> &Arc<PreparedRunInput> {
        &self.input
    }
    pub(crate) fn surface_view_offset(&self, owner: OwnerHandle, view: UiNodeId) -> Option<Vec2> {
        Some(
            self.target_rect(resource_input::Target { owner, view }, 0)
                .ok()?
                .min,
        )
    }
    pub(super) fn valid_world_hit(
        &self,
        hit: super::super::world_input::WorldPointerHit,
    ) -> Option<super::super::world_input::WorldPointerHit> {
        if self.world_input.is_captured() {
            return Some(hit);
        }
        let driver = self.driver(hit.owner).ok()?;
        let (view, boundary) = driver.surface_view(hit.node)?;
        let scene = driver.view_scene(view)?;
        if scene.surface_output(boundary)?.hit_revision != hit.hit_revision {
            return None;
        }
        let point = hit.point - self.surface_view_offset(hit.owner, view)?;
        scene.hit_within(boundary, point).then_some(hit)
    }
    pub fn world_pointer_at(&mut self, p: Vec2) -> Option<super::super::world_input::WorldPointerHit> {
        let hit = self.world_input.hit(p)?;
        self.valid_world_hit(hit)
    }
    pub(super) fn world_ray_at(
        &mut self,
        ray: Option<cell_3d::picking::PickRay>,
    ) -> Option<super::super::world_input::WorldPointerHit> {
        let hit = self.world_input.sample_ray(ray)?;
        self.valid_world_hit(hit)
    }
    pub fn world_input(&mut self) -> &mut super::super::world_input::WorldInput {
        &mut self.world_input
    }
    pub fn world_ui_caret(&self, owner: OwnerHandle, point: Vec2) -> Option<Vec2> {
        self.world_input.caret(owner, point)
    }
    pub fn world_ui_size(&self, owner: OwnerHandle) -> Option<Vec2> {
        self.regions
            .get(self.world_regions.get(&owner)?)
            .map(|r| r.size)
    }
    pub fn world_ui_owners(&self) -> impl Iterator<Item = OwnerHandle> + '_ {
        self.world_regions.keys().copied()
    }
    pub(crate) fn begin_world_mount(&mut self, owner: OwnerHandle, extent: [u32; 2]) -> Result<()> {
        if self.world_regions.len() >= self.limits.instances || self.mount_target.is_some() {
            return Err(RuntimeUiHostError::Budget);
        }
        let name = format!("$surface/{owner:?}");
        self.regions.insert(
            name.clone(),
            Region {
                size: Vec2::new(extent[0] as f32, extent[1] as f32),
                generation: 0,
                occupant: None,
                reserved: Some(owner),
            },
        );
        self.mount_target = Some((owner, name.clone()));
        self.world_regions.insert(owner, name);
        Ok(())
    }
    /// Collect detached and embedded widget scenes for the window GPU scheduler.
    pub fn export_gpu_plans(&self, plans: &mut Vec<eui::UiSurfacePlan>) {
        for record in self
            .ui
            .values()
            .filter(|r| !r.close_pending && (r.region.is_some() || r.internal_mount.is_some()))
        {
            for view in record.driver.view_roots() {
                if let Some(scene) = record.driver.view_scene(view) {
                    plans.extend_from_slice(scene.surface_plans());
                }
            }
        }
    }
    pub fn accept_gpu_surface(
        &mut self,
        image: eui::ExternalImageId,
        generation: u64,
        ready: bool,
    ) -> bool {
        self.ui
            .values_mut()
            .any(|r| r.driver.set_surface_ready(image, generation, ready))
    }

    /// The display host replaced its renderer and all detached texture allocations.
    pub fn invalidate_gpu_surface_residency(&mut self) {
        for record in self.ui.values_mut() {
            record.driver.invalidate_surface_residency();
        }
    }

    pub fn renderables(&self) -> Vec<RuntimeUiRenderable> {
        self.ui
            .iter()
            .filter(|(owner, _)| !self.world_regions.contains_key(owner))
            .filter_map(|(owner, record)| {
                record
                    .region
                    .as_ref()
                    .filter(|_| !record.close_pending)
                    .map(|(region, generation)| RuntimeUiRenderable {
                        owner: *owner,
                        asset: record.key,
                        root: record.root,
                        region: region.clone(),
                        mount_generation: *generation,
                    })
            })
            .collect()
    }
    /// Read the registered table, including empty and pending mount regions.
    /// The caller authorizes the exact Run's frozen resource closure.
    #[cfg(any(test, not(target_arch = "wasm32")))]
    pub fn observe_regions(&self, run: RunId) -> Result<Vec<RuntimeUiRegionObservation>> {
        if self.owners.keys().any(|owner| owner.run != run)
            || self.regions.values().any(|region| {
                region
                    .occupant
                    .into_iter()
                    .chain(region.reserved)
                    .any(|owner| owner.run != run)
            })
        {
            return Err(RuntimeUiHostError::InvalidHandle);
        }
        Ok(self
            .regions
            .iter()
            .map(|(name, region)| RuntimeUiRegionObservation {
                run,
                name: name.clone(),
                generation: region.generation,
                size: region.size,
                available: region.occupant.is_none() && region.reserved.is_none(),
                occupant: region.occupant,
                reserved: region.reserved,
            })
            .collect())
    }
    pub fn scene(&self, owner: OwnerHandle) -> Result<&UiScene> {
        Ok(self.record(owner)?.driver.main_scene())
    }
    pub fn blur_owner(&mut self, owner: OwnerHandle) -> Result<()> {
        if let Some(leaf) = self.focused_leaf.remove(&owner)
            && leaf != owner
        {
            self.record_mut(leaf)?
                .driver
                .set_host_focus(false)
                .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?;
        }
        self.internal_capture.remove(&owner);
        self.record_mut(owner)?
            .driver
            .set_host_focus(false)
            .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))
    }
    pub fn finish_input_batch(&mut self, owner: OwnerHandle) -> Result<()> {
        self.record_mut(owner)?.driver.finish_input_batch();
        Ok(())
    }
    pub fn composition_lease(&self, owner: OwnerHandle) -> Result<Option<RuntimeUiInputLease>> {
        let record = self.record(owner)?;
        let generation = record
            .mount_generation()
            .ok_or(RuntimeUiHostError::NotReady)?;
        Ok(record
            .driver
            .composition_lease()
            .map(|driver| RuntimeUiInputLease {
                owner,
                region_generation: generation,
                driver,
            }))
    }
    pub fn driver(&self, owner: OwnerHandle) -> Result<&RuntimeUiInstance> {
        Ok(&self.record(owner)?.driver)
    }
    pub fn driver_mut(&mut self, owner: OwnerHandle) -> Result<&mut RuntimeUiInstance> {
        Ok(&mut self.record_mut(owner)?.driver)
    }
    pub fn behavior_instance(&self, owner: OwnerHandle) -> Result<Option<InstanceHandle>> {
        Ok(self.record(owner)?.instance)
    }
    pub fn owner_asset(&self, owner: OwnerHandle) -> Result<FrozenAssetKey> {
        Ok(self.record(owner)?.key)
    }
    pub fn widget_handle(&self, owner: OwnerHandle, node: UiNodeId) -> Result<RuntimeObjectHandle> {
        self.record(owner)?
            .objects
            .get(&node)
            .copied()
            .ok_or(RuntimeUiHostError::InvalidHandle)
    }
    pub fn diagnostics(&self) -> impl Iterator<Item = &RuntimeUiHostError> {
        self.diagnostics.iter()
    }
    pub fn logs(&self) -> impl Iterator<Item = &str> {
        self.logs.iter().map(String::as_str)
    }
    pub fn take_focus_intents(&mut self) -> Vec<RuntimeUiFocusIntent> {
        self.focus_intents.drain(..).collect()
    }
    pub fn pending_len(&self) -> usize {
        self.pending.len()
    }
    pub fn owner_metadata(&self) -> Vec<(OwnerHandle, OwnerKind, Option<OwnerHandle>)> {
        self.owners
            .iter()
            .map(|(owner, meta)| (*owner, meta.kind, meta.parent))
            .collect()
    }
    pub(super) fn diagnose(&mut self, error: RuntimeUiHostError) {
        if self.diagnostics.len() == self.limits.diagnostics {
            self.diagnostics.pop_front();
        }
        if self.limits.diagnostics > 0 {
            self.diagnostics.push_back(error);
        }
    }
    pub(super) fn record(&self, owner: OwnerHandle) -> Result<&UiRecord> {
        self.ui.get(&owner).ok_or(RuntimeUiHostError::InvalidHandle)
    }
    pub(super) fn record_mut(&mut self, owner: OwnerHandle) -> Result<&mut UiRecord> {
        self.ui
            .get_mut(&owner)
            .ok_or(RuntimeUiHostError::InvalidHandle)
    }
    pub(super) fn caller(&self, scope: &InvocationScope) -> Result<()> {
        if let Some(error) = &self.preparation_error {
            return Err(RuntimeUiHostError::Driver(error.clone()));
        }
        scope
            .validate()
            .map_err(|_| RuntimeUiHostError::InvalidHandle)?;
        if !self.owners.contains_key(&scope.owner) {
            return Err(RuntimeUiHostError::InvalidHandle);
        }
        Ok(())
    }
    pub fn effect_scope(&self, scope: &InvocationScope) -> Result<()> {
        self.caller(scope)?;
        if self.host_gate != RuntimeInputGate::Running && self.debug_scope != Some(*scope) {
            return Err(RuntimeUiHostError::Paused);
        }
        Ok(())
    }
    pub(super) fn admit_value_budget(&mut self, owner: OwnerHandle) -> Result<()> {
        let base = self
            .ui
            .values()
            .map(|r| r.bytes)
            .sum::<usize>()
            .saturating_add(
                self.canonical_clipboard_completions
                    .iter()
                    .map(|(_, value)| input_frame::completion_bytes(value))
                    .sum::<usize>(),
            );
        let others = self
            .ui
            .iter()
            .filter(|(candidate, _)| **candidate != owner)
            .map(|(_, r)| r.driver.retained_value_bytes().saturating_mul(2))
            .sum::<usize>();
        let remaining = self
            .limits
            .source_bytes
            .checked_sub(base.saturating_add(others))
            .ok_or(RuntimeUiHostError::Budget)?
            / 2;
        self.record_mut(owner)?
            .driver
            .set_state_budget(remaining)
            .map_err(|_| RuntimeUiHostError::Budget)
    }
    pub(super) fn resource_key(&self, resource: FrozenResourceRef) -> Result<FrozenAssetKey> {
        if resource.kind != ResourceKind::Ui {
            return Err(RuntimeUiHostError::Unsupported);
        }
        for key in self.input.frozen.assets.keys() {
            if frozen_reference(&self.input.frozen, key.asset, key.pinned).ok() == Some(resource) {
                return Ok(*key);
            }
        }
        Err(RuntimeUiHostError::InvalidHandle)
    }
    pub(super) fn ui_owner(&self, scope: &InvocationScope, value: &Value) -> Result<OwnerHandle> {
        self.caller(scope)?;
        let owner = match value {
            Value::Handle(RuntimeHandle::Owner(owner)) => *owner,
            Value::Handle(RuntimeHandle::Instance(instance)) => {
                let record = self.record(instance.owner)?;
                if record.instance != Some(*instance) {
                    return Err(RuntimeUiHostError::InvalidHandle);
                }
                instance.owner
            }
            _ => return Err(RuntimeUiHostError::InvalidHandle),
        };
        let meta = self
            .owners
            .get(&owner)
            .ok_or(RuntimeUiHostError::InvalidHandle)?;
        if meta.kind != OwnerKind::Ui
            || owner.run != scope.run
            || (scope.owner != owner && meta.parent != Some(scope.owner))
        {
            return Err(RuntimeUiHostError::InvalidHandle);
        }
        self.record(owner)?;
        Ok(owner)
    }
    pub(super) fn widget_target(
        &self,
        scope: &InvocationScope,
        value: &Value,
    ) -> Result<(OwnerHandle, UiNodeId)> {
        self.caller(scope)?;
        let Value::Handle(RuntimeHandle::Object(handle)) = value else {
            return Err(RuntimeUiHostError::InvalidHandle);
        };
        if handle.owner != scope.owner || handle.kind != ObjectKind::UiWidget {
            return Err(RuntimeUiHostError::InvalidHandle);
        }
        let record = self.record(handle.owner)?;
        let node = record
            .objects
            .iter()
            .find(|(_, candidate)| *candidate == handle)
            .map(|(node, _)| *node)
            .ok_or(RuntimeUiHostError::InvalidHandle)?;
        Ok((handle.owner, node))
    }
    pub fn reserve_mount(&mut self, owner: OwnerHandle, region: &str) -> Result<u64> {
        let record = self.record(owner)?;
        if record.region.is_some() || record.mount_pending || record.close_pending {
            return Err(RuntimeUiHostError::NotReady);
        }
        let region_record = self
            .regions
            .get_mut(region)
            .ok_or(RuntimeUiHostError::RegionUnknown)?;
        if region_record.occupant.is_some() || region_record.reserved.is_some() {
            return Err(RuntimeUiHostError::RegionBusy);
        }
        region_record.reserved = Some(owner);
        let generation = region_record.generation;
        self.record_mut(owner)?.mount_pending = true;
        Ok(generation)
    }
    pub(super) fn enqueue(&mut self, pending: Pending) -> Result<()> {
        if self.pending.len() >= self.limits.pending {
            return Err(RuntimeUiHostError::Budget);
        }
        self.pending.push_back(pending);
        Ok(())
    }
    pub fn input_lease(&self, owner: OwnerHandle) -> Result<RuntimeUiInputLease> {
        let record = self.record(owner)?;
        let generation = record
            .mount_generation()
            .ok_or(RuntimeUiHostError::NotReady)?;
        if record.close_pending {
            return Err(RuntimeUiHostError::NotReady);
        }
        Ok(RuntimeUiInputLease {
            owner,
            region_generation: generation,
            driver: record.driver.input_lease(),
        })
    }
    pub(super) fn retire_unconsumed_input(&mut self) {
        // Retire only unconsumed input from the previous interaction epoch.
        // VM events, installation/task receipts and their unknown outcomes
        // have independent protocols and are deliberately left untouched.
        self.canonical_accessibility_actions.clear();
        self.canonical_clipboard_completions.clear();
        self.canonical_region_capture.clear();
        self.canonical_focused_region = None;
        self.focus_intents.clear();
        self.retire_internal_capture(|_, _| true);
        self.last_pointers.clear();
        for (_, frame) in &mut self.deferred_frames {
            frame.events.clear();
            frame.frame.actions.clear();
            frame.frame.ui_events.clear();
            frame.frame.clipboard_requests.clear();
            frame.frame.clipboard_text = None;
            frame.frame.ime_position = None;
        }
        // Reports acknowledge already consumed platform work; retain those
        // even though their former input batch can no longer be replayed.
        self.deferred_frames
            .retain(|(_, frame)| !frame.frame.clipboard_reports.is_empty());
    }
}
