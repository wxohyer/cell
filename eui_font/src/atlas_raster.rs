use super::*;

/// 独占借用图集的批写入目标；通过日志提交或回滚本轮字形，不回退旧纹理版本。
pub(super) struct AtlasRasterTarget<'a> {
    pub(super) atlas: &'a mut FontAtlas,
    pub(super) pending: &'a [PendingGlyph],
    pub(super) journal: Vec<GlyphJournalEntry>,
}
impl AtlasRasterTarget<'_> {
    pub(super) fn checkpoint(&self) -> AtlasGlyphCheckpoint {
        AtlasGlyphCheckpoint {
            cursor_x: self.atlas.cursor_x,
            cursor_y: self.atlas.cursor_y,
            row_height: self.atlas.row_height,
            row_start: self.atlas.row_start,
            journal_start: self.journal.len(),
        }
    }
    pub(super) fn item(
        &self,
        request: &RasterBatchRequest<'_>,
    ) -> Result<&PendingGlyph, FontLoadError> {
        let item = self
            .pending
            .get(request.token)
            .ok_or(FontLoadError::Invalid("glyph batch token"))?;
        let key = &item.key;
        if request.source != key.source
            || request.collection_index != key.collection_index
            || request.glyph as usize != key.glyph_index
            || request.instance != &key.instance
        {
            return Err(FontLoadError::Invalid("glyph batch request identity"));
        }
        self.atlas.validate_glyph_source(key)?;
        Ok(item)
    }
    pub(super) fn rollback_to(&mut self, checkpoint: AtlasGlyphCheckpoint) {
        for entry in self.journal[checkpoint.journal_start..].iter().rev() {
            self.atlas.glyphs.remove(&self.pending[entry.token].key);
            let p = entry.placement;
            if p.width == 0 || p.height == 0 {
                continue;
            }
            let right =
                p.x.saturating_add(p.width)
                    .saturating_add(1)
                    .min(self.atlas.width);
            let bottom =
                p.y.saturating_add(p.height)
                    .saturating_add(1)
                    .min(self.atlas.height);
            let x = p.x.min(right);
            let y = p.y.min(bottom);
            for row in y..bottom {
                let start = (row * self.atlas.width + x) as usize;
                let end = (row * self.atlas.width + right) as usize;
                self.atlas.atlas[start..end].fill(0);
            }
            if right > x && bottom > y {
                self.atlas.texture_state.write(TextureDirtyRegion {
                    x,
                    y,
                    width: right - x,
                    height: bottom - y,
                });
            }
            if p.reused_slot && p.slot_width > 0 && p.slot_height > 0 {
                self.atlas.free_slots.push(AtlasFreeSlot {
                    x: p.x,
                    y: p.y,
                    width: p.slot_width,
                    height: p.slot_height,
                });
            }
        }
        self.journal.truncate(checkpoint.journal_start);
        self.atlas.cursor_x = checkpoint.cursor_x;
        self.atlas.cursor_y = checkpoint.cursor_y;
        self.atlas.row_height = checkpoint.row_height;
        self.atlas.row_start = checkpoint.row_start;
    }
}
impl RasterBatchTarget for AtlasRasterTarget<'_> {
    type Admission = GlyphPlacement;
    type Checkpoint = AtlasGlyphCheckpoint;
    type Error = FontLoadError;
    fn backend_error(error: backend::BackendError) -> Self::Error {
        backend_error(error)
    }
    fn begin(
        &mut self,
        requests: &[RasterBatchRequest<'_>],
    ) -> Result<Self::Checkpoint, Self::Error> {
        let mut tokens = std::collections::HashSet::new();
        tokens
            .try_reserve(requests.len())
            .map_err(|_| FontLoadError::Allocation)?;
        for request in requests {
            let item = self.item(request)?;
            if !tokens.insert(request.token) || self.atlas.glyphs.contains_key(&item.key) {
                return Err(FontLoadError::Invalid(
                    "glyph batch must contain unique misses",
                ));
            }
        }
        self.journal
            .try_reserve(requests.len())
            .map_err(|_| FontLoadError::Allocation)?;
        self.atlas
            .glyphs
            .try_reserve(requests.len())
            .map_err(|_| FontLoadError::Allocation)?;
        self.atlas.raster_journal_peak_bytes = self.atlas.raster_journal_peak_bytes.max(
            self.journal
                .capacity()
                .saturating_mul(std::mem::size_of::<GlyphJournalEntry>()),
        );
        Ok(self.checkpoint())
    }
    fn admit(
        &mut self,
        request: &RasterBatchRequest<'_>,
        paint: Option<Bounds>,
    ) -> Result<Self::Admission, Self::Error> {
        let item = self.item(request)?;
        let (width, height) = if let Some(b) = paint {
            let width = b.right - b.left;
            let height = b.bottom - b.top;
            if ![b.left, b.top, b.right, b.bottom, width, height]
                .iter()
                .all(|value| value.is_finite())
                || width < 0.0
                || height < 0.0
                || width.fract() != 0.0
                || height.fract() != 0.0
            {
                return Err(FontLoadError::AtlasDimensions);
            }
            (width as usize, height as usize)
        } else {
            (0, 0)
        };
        if item
            .expected
            .is_some_and(|expected| expected != (width, height))
        {
            return Err(FontLoadError::AtlasDimensions);
        }
        self.atlas.plan_glyph_with_lru(width, height)
    }
    fn commit(
        &mut self,
        request: &RasterBatchRequest<'_>,
        admission: Self::Admission,
        bitmap: RasterGlyph,
    ) -> Result<(), Self::Error> {
        let key = self.item(request)?.key.clone();
        // begin 已预留容量；提交前先记录当前位置，
        // 包括扩容/提交部分失败时的当前 key。
        self.journal.push(GlyphJournalEntry {
            token: request.token,
            placement: admission,
        });
        self.atlas.glyph_rasterizations = self.atlas.glyph_rasterizations.saturating_add(1);
        self.atlas.commit_glyph(
            key,
            &GlyphBitmapMetrics {
                width: bitmap.width as usize,
                height: bitmap.height as usize,
            },
            &bitmap.alpha,
            admission,
        )
    }
    fn finish(&mut self, _: Self::Checkpoint) { /* run-level owner keeps the journal until all faces finish */
    }
    fn rollback(&mut self, checkpoint: Self::Checkpoint, _: &[RasterBatchRequest<'_>]) {
        self.rollback_to(checkpoint);
    }
}

impl FontAtlas {
    /// 返回贴图尺寸，供渲染管线创建/resize 纹理使用
    pub fn texture_dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// 返回贴图原始灰度数据
    pub fn texture_data(&self) -> &[u8] {
        &self.atlas
    }

    /// 设置高分屏倍率，并清空旧字形缓存。
    ///
    /// 字体大小和控件坐标继续使用逻辑像素；只有字体图集按设备像素生成，
    /// 避免 Retina 屏幕把低分辨率字形纹理放大后产生模糊。
    pub fn set_scale_factor(&mut self, scale_factor: f32) -> bool {
        let scale_factor = if scale_factor.is_finite() && scale_factor > 0.0 {
            scale_factor
        } else {
            1.0
        };
        if (self.scale_factor - scale_factor).abs() <= 0.001 {
            return false;
        }

        self.scale_factor = scale_factor;
        self.reduced_zoom_quality = false;
        self.measurement.set_scale(scale_factor);
        self.clear_glyph_cache();
        true
    }

    /// 读取逻辑像素到设备像素的栅格倍率。
    pub fn scale_factor(&self) -> f32 {
        self.scale_factor
    }

    /// 判断贴图是否有新增内容（需要重新上传到 GPU），并重置脏标记
    pub fn take_dirty(&mut self) -> bool {
        self.texture_state.take_dirty().is_some()
    }

    /// 取走当前累计像素脏矩形；多消费者宿主应使用带上传版本的入口防止漏传。
    pub fn take_dirty_region(&mut self) -> Option<TextureDirtyRegion> {
        self.texture_state.take_dirty()
    }

    /// 当前采样版本与像素版本，不依赖其他消费者进度。
    pub fn texture_version(&self) -> TextureVersion {
        self.texture_state.version()
    }

    /// 根据本消费者上次成功上传版本计算上传区域。
    /// 上传后保存当前版本；落后的消费者会得到完整区域。
    pub fn take_dirty_region_since(
        &mut self,
        uploaded: Option<TextureVersion>,
    ) -> Option<TextureDirtyRegion> {
        self.texture_state.take_since(uploaded)
    }

    pub(super) fn check_glyph_dimensions(
        &self,
        width: usize,
        height: usize,
    ) -> Result<(), FontLoadError> {
        let pixels = width
            .checked_mul(height)
            .ok_or(FontLoadError::AtlasCapacity)?;
        if width >= self.limits.max_dimension as usize
            || height >= self.limits.max_dimension as usize
            || pixels > self.limits.max_bytes
        {
            return Err(FontLoadError::AtlasCapacity);
        }
        Ok(())
    }

    pub(super) fn prepare_glyph_pixels<'a>(
        &mut self,
        requested: impl IntoIterator<
            Item = Result<(&'a GlyphKey, Option<(usize, usize)>), FontLoadError>,
        >,
    ) -> Result<(), FontLoadError> {
        if let Some(error) = self.last_error() {
            return Err(error);
        }
        let limits = BackendLimits::default();
        let mut pending: Vec<PendingGlyph> = Vec::new();
        let mut unique: HashMap<GlyphKey, usize> = HashMap::new();
        for request in requested {
            let (key, expected) = request?;
            self.validate_glyph_source(key)?;
            if let Some(info) = self.glyphs.get_mut(key) {
                if expected.is_some_and(|size| info.size != Vec2::new(size.0 as f32, size.1 as f32))
                {
                    return Err(FontLoadError::AtlasDimensions);
                }
                info.last_used_frame = self.frame_index;
                continue;
            }
            if let Some(&at) = unique.get(key) {
                if pending[at].expected != expected {
                    return Err(FontLoadError::AtlasDimensions);
                }
                continue;
            }
            if pending.len() >= limits.glyphs {
                return Err(FontLoadError::AtlasCapacity);
            }
            if !key.instance.ppem().is_finite()
                || key.instance.ppem() > self.limits.max_dimension as f32
            {
                return Err(FontLoadError::AtlasCapacity);
            }
            pending
                .try_reserve(1)
                .map_err(|_| FontLoadError::Allocation)?;
            unique
                .try_reserve(1)
                .map_err(|_| FontLoadError::Allocation)?;
            unique.insert(key.clone(), pending.len());
            pending.push(PendingGlyph {
                key: key.clone(),
                expected,
            });
        }
        if pending.is_empty() {
            return Ok(());
        }
        // 整段完全命中缓存时，无需后端工作或退役作用域。
        let _retirement = self.manager.backend_scope();
        // 任何后端回调持有 FaceState 前，先取得全部租约。
        let mut groups: Vec<GlyphRasterGroup> = Vec::new();
        let mut by_instance = HashMap::new();
        for (token, item) in pending.iter().enumerate() {
            let identity = (
                item.key.source,
                item.key.collection_index,
                item.key.instance.clone(),
            );
            let at = if let Some(&at) = by_instance.get(&identity) {
                at
            } else {
                let face = self.manager.backend_face(FontId(item.key.font_id))?;
                if face.source_key() != item.key.source
                    || face.collection_index() != item.key.collection_index
                {
                    return Err(FontLoadError::Invalid(
                        "glyph backend face identity changed",
                    ));
                }
                groups
                    .try_reserve(1)
                    .map_err(|_| FontLoadError::Allocation)?;
                by_instance
                    .try_reserve(1)
                    .map_err(|_| FontLoadError::Allocation)?;
                let at = groups.len();
                by_instance.insert(identity, at);
                groups.push(GlyphRasterGroup {
                    face,
                    tokens: Vec::new(),
                });
                at
            };
            groups[at]
                .tokens
                .try_reserve(1)
                .map_err(|_| FontLoadError::Allocation)?;
            groups[at].tokens.push(token);
        }
        // 去重/分组查询表在回调中不再需要；
        // 其 key 副本与桶在源借用和栅格临时缓冲建立前释放。
        drop(unique);
        drop(by_instance);
        // 整段日志还负责在后续分组/来源失败时回滚此前成功的字体分组。
        // 这里不保留字形像素或轮廓路径。
        let mut target = AtlasRasterTarget {
            atlas: self,
            pending: &pending,
            journal: Vec::new(),
        };
        let checkpoint = target.checkpoint();
        let result = (|| {
            for group in &groups {
                let mut requests = Vec::new();
                requests
                    .try_reserve_exact(group.tokens.len())
                    .map_err(|_| FontLoadError::Allocation)?;
                for &token in &group.tokens {
                    let key = &pending[token].key;
                    requests.push(RasterBatchRequest {
                        token,
                        source: key.source,
                        collection_index: key.collection_index,
                        glyph: key.glyph_index as u32,
                        instance: &key.instance,
                    });
                }
                group
                    .face
                    .rasterize_batch(&requests, limits, true, &mut target)?;
            }
            Ok(())
        })();
        match result {
            Ok(()) => {
                target.journal.clear();
                Ok(())
            }
            Err(error) => {
                target.rollback_to(checkpoint);
                Err(error)
            }
        }
    }

    pub(super) fn plan_glyph(
        &self,
        width: usize,
        height: usize,
    ) -> Result<GlyphPlacement, FontLoadError> {
        self.check_glyph_dimensions(width, height)?;
        if self.glyphs.len() >= self.limits.max_glyphs {
            return Err(FontLoadError::AtlasCapacity);
        }
        let width = u32::try_from(width).map_err(|_| FontLoadError::AtlasCapacity)?;
        let height = u32::try_from(height).map_err(|_| FontLoadError::AtlasCapacity)?;
        let mut placement = GlyphPlacement {
            x: self.cursor_x,
            y: self.cursor_y,
            row_height: self.row_height,
            row_start: self.row_start,
            width,
            height,
            slot_width: width,
            slot_height: height,
            target_width: self.width,
            target_height: self.height,
            reused_slot: false,
        };
        if width == 0 || height == 0 {
            return Ok(placement);
        }
        // Dimensions are bounded by set_limits (8192), including the one-pixel gutter.
        let (w, h) = (width + 1, height + 1);
        if placement.x + w > self.width {
            placement.x = self.row_start;
            placement.y += self.row_height;
            placement.row_height = 0;
        }
        if placement.x + w <= self.width && placement.y + h <= self.height {
            return Ok(placement);
        }

        // Grow into a disjoint strip. Restarting at its top/left uses the new
        // pixels without relocating any glyph referenced by a retained mesh.
        let mut candidates = [(0, self.height), (self.width, 0)];
        if self.width < self.height {
            candidates.swap(0, 1);
        }
        if self.cursor_x == 0 && self.cursor_y == 0 && self.row_height == 0 {
            candidates[0] = (0, 0);
        }
        for (x, y) in candidates {
            let target_width = self.width.max((x + w).next_power_of_two());
            let target_height = self.height.max((y + h).next_power_of_two());
            if target_width <= self.limits.max_dimension
                && target_height <= self.limits.max_dimension
                && target_width as usize * target_height as usize <= self.limits.max_bytes
            {
                return Ok(GlyphPlacement {
                    x,
                    y,
                    row_start: x,
                    row_height: 0,
                    target_width,
                    target_height,
                    ..placement
                });
            }
        }
        Err(FontLoadError::AtlasCapacity)
    }

    /// 结合 `frame_index` 代次的图集分配：
    /// 1. 优先走原 shelf / 扩容快路径；
    /// 2. 满时优先复用已释放空闲槽位或淘汰最久未使用的历史帧槽位（`last_used_frame < frame_index`）；
    /// 3. 若整张图集均无当前帧 in-flight 字形，则安全重置 shelf 供新帧复用；
    /// 4. 若当前帧已占满整张图集，绝不覆盖 in-flight 槽位，返回 `AtlasCapacity` 交由上层降级处理。
    pub(super) fn plan_glyph_with_lru(
        &mut self,
        width: usize,
        height: usize,
    ) -> Result<GlyphPlacement, FontLoadError> {
        match self.plan_glyph(width, height) {
            Ok(placement) => return Ok(placement),
            Err(FontLoadError::AtlasCapacity) => {}
            Err(other) => return Err(other),
        }
        self.check_glyph_dimensions(width, height)?;
        let req_w = u32::try_from(width).map_err(|_| FontLoadError::AtlasCapacity)?;
        let req_h = u32::try_from(height).map_err(|_| FontLoadError::AtlasCapacity)?;

        // 1. 若有已释放的合适空闲槽位且未触及 max_glyphs，直接最佳适配复用。
        if req_w > 0 && req_h > 0 && self.glyphs.len() < self.limits.max_glyphs {
            if let Some(slot_idx) = self.find_best_free_slot(req_w, req_h) {
                let slot = self.free_slots.swap_remove(slot_idx);
                return Ok(GlyphPlacement {
                    x: slot.x,
                    y: slot.y,
                    row_height: self.row_height,
                    row_start: self.row_start,
                    width: req_w,
                    height: req_h,
                    slot_width: slot.width,
                    slot_height: slot.height,
                    target_width: self.width,
                    target_height: self.height,
                    reused_slot: true,
                });
            }
        }

        // 2. 单次遍历同时统计历史帧/in-flight 数量，并记录最佳尺寸匹配槽位与最旧历史槽位。
        let current_frame = self.frame_index;
        let mut stale_count = 0usize;
        let mut in_flight_count = 0usize;
        let mut best_fit: Option<(&GlyphKey, u64, u64)> = None;
        let mut oldest: Option<(&GlyphKey, u64)> = None;
        let can_reuse_slot = req_w > 0 && req_h > 0;
        let at_glyph_limit = self.glyphs.len() >= self.limits.max_glyphs;

        for (key, info) in &self.glyphs {
            if info.last_used_frame < current_frame {
                stale_count += 1;
                if can_reuse_slot && info.slot_width >= req_w && info.slot_height >= req_h {
                    let area = u64::from(info.slot_width) * u64::from(info.slot_height);
                    let replace = match best_fit {
                        None => true,
                        Some((_, best_frame, best_area)) => {
                            (info.last_used_frame, area) < (best_frame, best_area)
                        }
                    };
                    if replace {
                        best_fit = Some((key, info.last_used_frame, area));
                    }
                }
                if at_glyph_limit {
                    let replace = match oldest {
                        None => true,
                        Some((_, oldest_frame)) => info.last_used_frame < oldest_frame,
                    };
                    if replace {
                        oldest = Some((key, info.last_used_frame));
                    }
                }
            } else {
                in_flight_count += 1;
            }
        }
        let best_fit_key = best_fit.map(|(k, _, _)| k.clone());
        let oldest_key = oldest.map(|(k, _)| k.clone());

        if stale_count == 0 {
            // 单帧内整张图集均处于 in-flight，绝不覆盖正在绘制的槽位。
            return Err(FontLoadError::AtlasCapacity);
        }

        // 3. 若当前帧尚无任何 in-flight 字形，整体重置 shelf 回收全部历史帧空间。
        if in_flight_count == 0 {
            self.lru_evictions = self.lru_evictions.saturating_add(stale_count as u64);
            self.clear_glyph_cache();
            return self.plan_glyph(width, height);
        }

        // 4. 混合场景：优先复用最久未使用且尺寸可容纳 req_w x req_h 的历史帧槽位。
        if let Some(victim_key) = best_fit_key {
            if let Some(evicted) = self.evict_glyph_slot(&victim_key) {
                return Ok(GlyphPlacement {
                    x: evicted.x,
                    y: evicted.y,
                    row_height: self.row_height,
                    row_start: self.row_start,
                    width: req_w,
                    height: req_h,
                    slot_width: evicted.width,
                    slot_height: evicted.height,
                    target_width: self.width,
                    target_height: self.height,
                    reused_slot: true,
                });
            }
        }

        // 5. 若是触及 max_glyphs 上限，淘汰最旧的历史帧字形后再重试 shelf 分配。
        if let Some(oldest_key) = oldest_key {
            if let Some(slot) = self.evict_glyph_slot(&oldest_key) {
                if slot.width > 0 && slot.height > 0 {
                    self.free_slots.push(slot);
                }
                return self.plan_glyph(width, height);
            }
        }

        Err(FontLoadError::AtlasCapacity)
    }

    fn find_best_free_slot(&self, width: u32, height: u32) -> Option<usize> {
        self.free_slots
            .iter()
            .enumerate()
            .filter(|(_, s)| s.width >= width && s.height >= height)
            .min_by_key(|(_, s)| u64::from(s.width) * u64::from(s.height))
            .map(|(idx, _)| idx)
    }

    fn evict_glyph_slot(&mut self, key: &GlyphKey) -> Option<AtlasFreeSlot> {
        let info = self.glyphs.remove(key)?;
        self.lru_evictions = self.lru_evictions.saturating_add(1);
        self.measurement
            .retire_projections(self.texture_version().identity);
        if info.slot_width > 0 && info.slot_height > 0 {
            let right = info
                .slot_x
                .saturating_add(info.slot_width)
                .min(self.width);
            let bottom = info
                .slot_y
                .saturating_add(info.slot_height)
                .min(self.height);
            for row in info.slot_y..bottom {
                let start = (row * self.width + info.slot_x) as usize;
                let end = (row * self.width + right) as usize;
                self.atlas[start..end].fill(0);
            }
            self.texture_state.write(TextureDirtyRegion {
                x: info.slot_x,
                y: info.slot_y,
                width: right.saturating_sub(info.slot_x),
                height: bottom.saturating_sub(info.slot_y),
            });
        }
        self.texture_state
            .invalidate_coordinates(self.width, self.height, true);
        Some(AtlasFreeSlot {
            x: info.slot_x,
            y: info.slot_y,
            width: info.slot_width,
            height: info.slot_height,
        })
    }

    pub(super) fn commit_glyph(
        &mut self,
        key: GlyphKey,
        metrics: &GlyphBitmapMetrics,
        bitmap: &[u8],
        placement: GlyphPlacement,
    ) -> Result<(), FontLoadError> {
        let GlyphPlacement {
            x,
            y,
            row_height,
            row_start,
            width,
            height,
            slot_width,
            slot_height,
            target_width,
            target_height,
            reused_slot,
        } = placement;
        if metrics.width != width as usize
            || metrics.height != height as usize
            || bitmap.len()
                != metrics
                    .width
                    .checked_mul(metrics.height)
                    .ok_or(FontLoadError::AtlasCapacity)?
        {
            return Err(FontLoadError::AtlasDimensions);
        }
        let current_frame = self.frame_index;
        if width == 0 || height == 0 {
            self.glyphs.insert(
                key,
                GlyphInfo {
                    uv_min: Vec2::ZERO,
                    uv_max: Vec2::ZERO,
                    size: Vec2::ZERO,
                    slot_x: 0,
                    slot_y: 0,
                    slot_width: 0,
                    slot_height: 0,
                    last_used_frame: current_frame,
                },
            );
            return Ok(());
        }
        self.resize_atlas(target_width, target_height)?;
        let logical_px = key.instance.ppem() / self.scale_factor.max(1e-3);
        let darken = self.stem_darkening;
        let apply_darken = darken.applies_to_logical_px(logical_px);
        for row in 0..height {
            let dst = ((y + row) * self.width + x) as usize;
            let src = (row * width) as usize;
            let dst_slice = &mut self.atlas[dst..dst + width as usize];
            let src_slice = &bitmap[src..src + width as usize];
            if apply_darken {
                for (d, &s) in dst_slice.iter_mut().zip(src_slice.iter()) {
                    *d = darken.darken_coverage(s, logical_px);
                }
            } else {
                dst_slice.copy_from_slice(src_slice);
            }
        }
        self.glyphs.insert(
            key,
            GlyphInfo {
                uv_min: Vec2::new(x as f32 / self.width as f32, y as f32 / self.height as f32),
                uv_max: Vec2::new(
                    (x + width) as f32 / self.width as f32,
                    (y + height) as f32 / self.height as f32,
                ),
                size: Vec2::new(width as f32, height as f32),
                slot_x: x,
                slot_y: y,
                slot_width,
                slot_height,
                last_used_frame: current_frame,
            },
        );
        if !reused_slot {
            self.cursor_x = x + width + 1;
            self.cursor_y = y;
            self.row_height = row_height.max(height + 1);
            self.row_start = row_start;
        }
        self.texture_state.write(TextureDirtyRegion {
            x,
            y,
            width,
            height,
        });
        Ok(())
    }

    /// 先准入再分配；失败不得重置或复用旧字形像素。
    pub(super) fn resize_atlas(&mut self, width: u32, height: u32) -> Result<(), FontLoadError> {
        if (width, height) == (self.width, self.height) {
            return Ok(());
        }
        let bytes = (width as usize)
            .checked_mul(height as usize)
            .ok_or(FontLoadError::AtlasCapacity)?;
        if width > self.limits.max_dimension
            || height > self.limits.max_dimension
            || bytes > self.limits.max_bytes
        {
            return Err(FontLoadError::AtlasCapacity);
        }
        let mut pixels = Vec::new();
        pixels
            .try_reserve_exact(bytes)
            .map_err(|_| FontLoadError::Allocation)?;
        pixels.resize(bytes, 0);
        for row in 0..self.height {
            let src = (row * self.width) as usize;
            let dst = (row * width) as usize;
            pixels[dst..dst + self.width as usize]
                .copy_from_slice(&self.atlas[src..src + self.width as usize]);
        }
        let scale = Vec2::new(
            self.width as f32 / width as f32,
            self.height as f32 / height as f32,
        );
        self.atlas = pixels;
        self.width = width;
        self.height = height;
        for glyph in self.glyphs.values_mut() {
            glyph.uv_min.x *= scale.x;
            glyph.uv_min.y *= scale.y;
            glyph.uv_max.x *= scale.x;
            glyph.uv_max.y *= scale.y;
        }
        self.texture_state
            .invalidate_coordinates(width, height, false);
        Ok(())
    }

    pub(super) fn clear_glyph_cache(&mut self) {
        self.measurement
            .retire_projections(self.texture_version().identity);
        self.atlas.fill(0);
        self.cursor_x = 0;
        self.cursor_y = 0;
        self.row_height = 0;
        self.row_start = 0;
        self.glyphs.clear();
        self.free_slots.clear();
        self.texture_state
            .invalidate_coordinates(self.width, self.height, true);
    }

    #[cfg(test)]
    pub(super) fn insert_glyph(
        &mut self,
        key: GlyphKey,
        metrics: &GlyphBitmapMetrics,
        bitmap: &[u8],
    ) -> Result<(), FontLoadError> {
        let placement = self.plan_glyph_with_lru(metrics.width, metrics.height)?;
        self.commit_glyph(key, metrics, bitmap, placement)
    }
}
