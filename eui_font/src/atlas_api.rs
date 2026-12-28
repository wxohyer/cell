use super::*;

impl FontAtlas {
    /// 通过字节数组构建字体，初始化一个默认大小的贴图
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, FontLoadError> {
        let mut manager = FontManager::platform_default();
        let id = manager.register_font("Application Default", bytes)?;
        manager.set_default_family(
            FontRole::Ui,
            FontFamilyList::new([FontFamily::named("Application Default")]),
        );
        let atlas = Self::with_manager(manager);
        debug_assert_eq!(id.0 as usize, atlas.manager.database().len() - 1);
        Ok(atlas)
    }

    /// 生成一个共享引用，便于 UI 中多处同时使用
    pub fn default_shared() -> SharedFontAtlas {
        Rc::new(RefCell::new(Self::default()))
    }

    /// 在图集中追加一套字体，返回对应的 FontId。
    pub fn add_font_from_bytes(&mut self, bytes: &[u8]) -> Result<FontId, FontLoadError> {
        self.metrics_revision = self.metrics_revision.wrapping_add(1);
        self.measurement.invalidate_catalog(self.metrics_revision);
        let family = format!("Application Font {}", self.manager.database().len());
        self.manager.register_font(family, bytes)
    }

    /// 围绕应用配置的字体管理器构建图集。
    pub fn with_manager(manager: FontManager) -> Self {
        let width = INITIAL_ATLAS_SIZE;
        let height = INITIAL_ATLAS_SIZE;
        let texture_state = TextureState::new(width, height);
        let error: SharedFontError = Default::default();
        let measurement = LogicalMeasurementService::new(
            manager.clone(),
            texture_state.version().identity,
            error.clone(),
        );
        let projection_owner = measurement.projection_owner(texture_state.version().identity);
        Self {
            manager,
            metrics_revision: 0,
            atlas: vec![0; (width * height) as usize],
            width,
            height,
            cursor_x: 0,
            cursor_y: 0,
            row_height: 0,
            row_start: 0,
            glyphs: HashMap::new(),
            measurement,
            scale_factor: 1.0,
            reduced_zoom_quality: false,
            texture_state,
            limits: FontAtlasLimits::default(),
            glyph_rasterizations: 0,
            raster_journal_peak_bytes: 0,
            frame_index: 0,
            free_slots: Vec::new(),
            lru_evictions: 0,
            stem_darkening: StemDarkeningConfig::default(),
            _projection_owner: projection_owner,
        }
    }

    /// 读取后续图集准入使用的当前资源上限。
    pub fn limits(&self) -> FontAtlasLimits {
        self.limits
    }

    /// 调整宿主/设备限制，不丢弃现有活动采样坐标。
    /// 请求失败时限制和图集内容均保持不变。
    pub fn set_limits(&mut self, limits: FontAtlasLimits) -> Result<(), FontLoadError> {
        if limits.max_dimension == 0
            || limits.max_dimension > 8192
            || limits.max_bytes == 0
            || limits.max_bytes > 64 * 1024 * 1024
            || limits.max_glyphs == 0
            || limits.max_glyphs > 262_144
        {
            return Err(FontLoadError::AtlasDimensions);
        }
        if self.width > limits.max_dimension
            || self.height > limits.max_dimension
            || self.atlas.len() > limits.max_bytes
            || self.glyphs.len() > limits.max_glyphs
        {
            return Err(FontLoadError::AtlasCapacity);
        }
        if self.limits != limits {
            self.measurement
                .retire_projections(self.texture_version().identity);
        }
        self.limits = limits;
        Ok(())
    }

    /// 供宿主整帧失败路径读取的诊断锁存。
    /// 取走错误不会使失败的 TextLayout 变为有效。
    pub fn take_error(&mut self) -> Option<FontLoadError> {
        self.measurement.take_error()
    }
    /// 读取共享准备错误锁存，不清除错误。
    pub fn last_error(&self) -> Option<FontLoadError> {
        self.measurement.last_error()
    }
    /// 读取该图集累计完成的字形栅格化次数。
    pub fn glyph_rasterizations(&self) -> u64 {
        self.glyph_rasterizations
    }

    /// 推进字形图集的帧代次；历史帧槽位可在图集满时按 LRU 安全淘汰，当前帧 in-flight 槽位绝不被覆盖。
    pub fn begin_frame(&mut self) {
        self.frame_index = self.frame_index.saturating_add(1);
    }

    /// 读取当前图集帧代次。
    pub fn frame_index(&self) -> u64 {
        self.frame_index
    }

    /// 读取累计 LRU 淘汰的字形数量。
    pub fn lru_evictions(&self) -> u64 {
        self.lru_evictions
    }

    /// 读取小字号轻量笔画加浓配置。
    pub fn stem_darkening(&self) -> StemDarkeningConfig {
        self.stem_darkening
    }

    /// 运行时切换小字号笔画加浓配置（A/B 开关）；变更时清空字形像素缓存以便立即生效。
    pub fn set_stem_darkening(&mut self, config: StemDarkeningConfig) -> bool {
        if self.stem_darkening == config {
            return false;
        }
        self.stem_darkening = config;
        self.clear_glyph_cache();
        true
    }
    /// 锁存当前候选的字体错误，供后续绘制和宿主整帧失败路径读取。
    #[doc(hidden)]
    pub fn record_error(&self, error: FontLoadError) {
        self.measurement.record_error(error);
    }

    /// Maximum physical ppem for scalable canvas text. Ordinary text keeps its
    /// requested resolution. A DPI change starts a fresh, full-quality atlas.
    pub fn zoom_raster_limit(&self) -> f32 {
        if self.reduced_zoom_quality {
            64.0
        } else {
            128.0
        }
    }

    /// One quality fallback per device scale, only between rejected frames.
    pub fn reduce_zoom_quality(&mut self) -> bool {
        if self.reduced_zoom_quality {
            return false;
        }
        self.reduced_zoom_quality = true;
        self.trim_glyph_cache();
        true
    }

    /// 显式空闲/退役操作；此前保留的布局会在新 epoch 下重建。
    pub fn trim_glyph_cache(&mut self) {
        self.clear_glyph_cache();
        self.glyphs = HashMap::new();
        let width = INITIAL_ATLAS_SIZE.min(self.width);
        let height = INITIAL_ATLAS_SIZE.min(self.height);
        if (width, height) != (self.width, self.height) {
            self.atlas.truncate((width * height) as usize);
            self.atlas.shrink_to_fit();
            self.width = width;
            self.height = height;
            self.texture_state
                .invalidate_coordinates(width, height, true);
        }
        self.atlas.shrink_to_fit();
    }

    /// 只读访问本图集的字体目录和匹配服务。
    pub fn font_manager(&self) -> &FontManager {
        &self.manager
    }

    /// 取得管理器可变借用前，推进度量修订、清空字形缓存并使共享逻辑目录失效。
    /// 应用注册或切换字体后，下一次测量将同步新目录。
    pub fn font_manager_mut(&mut self) -> &mut FontManager {
        self.metrics_revision = self.metrics_revision.wrapping_add(1);
        self.clear_glyph_cache();
        self.measurement.invalidate_catalog(self.metrics_revision);
        &mut self.manager
    }

    /// 布局一段文本，同时生成对应的字形四边形及整体包围盒
    pub fn layout_text(
        &mut self,
        text: &str,
        font_size: f32,
        origin: Vec2,
        max_width: Option<f32>,
    ) -> TextLayout {
        self.layout_text_with_request(text, font_size, origin, max_width, &FontRequest::default())
    }

    /// 按主题字体角色布局并准备字形像素，返回带采样来源的可绘制布局。
    pub fn layout_text_with_role(
        &mut self,
        text: &str,
        font_size: f32,
        origin: Vec2,
        max_width: Option<f32>,
        role: FontRole,
    ) -> TextLayout {
        self.layout_text_with_request(text, font_size, origin, max_width, &FontRequest::role(role))
    }

    /// 按显式字族优先列表布局并准备字形像素，仍使用管理器的确定性后备链。
    pub fn layout_text_with_families(
        &mut self,
        text: &str,
        font_size: f32,
        origin: Vec2,
        max_width: Option<f32>,
        families: FontFamilyList,
    ) -> TextLayout {
        self.layout_text_with_request(
            text,
            font_size,
            origin,
            max_width,
            &FontRequest::families(families),
        )
    }

    /// 使用指定字体布局文本。
    pub fn layout_text_with_font(
        &mut self,
        text: &str,
        font_size: f32,
        origin: Vec2,
        max_width: Option<f32>,
        font_id: FontId,
    ) -> TextLayout {
        let chain = self.manager.chain_with_primary(font_id);
        self.layout_text_with_chain(
            text,
            font_size,
            origin,
            TextLayoutOptions {
                max_width,
                ..TextLayoutOptions::default()
            },
            &chain,
        )
    }

    /// 同步管理器目录后克隆共享逻辑测量服务，供测量时避开图集二次借用。
    #[doc(hidden)]
    pub fn measurement_service(&mut self) -> LogicalMeasurementService {
        self.measurement.sync_catalog(&self.manager);
        self.measurement.clone()
    }
    /// 读取逻辑布局资格戳，不受仅像素裁减或扩容影响。
    #[doc(hidden)]
    pub fn measurement_stamp(&self) -> MeasurementStamp {
        self.measurement.measurement_stamp()
    }
    /// 通过唯一逻辑服务测量文本，返回共享不可变几何；不准备位图或写图集。
    #[doc(hidden)]
    pub fn try_measure_text_with_request_and_options(
        &mut self,
        text: &str,
        font_size: f32,
        options: TextLayoutOptions,
        request: &FontRequest,
    ) -> Result<std::sync::Arc<MeasuredText>, FontLoadError> {
        self.measurement_service()
            .try_measure_text_with_request_and_options(text, font_size, options, request)
    }
    /// 测量带样式文本，不准备位图像素，也不修改图集纹理。
    pub fn try_measure_text_size_with_request_and_options(
        &mut self,
        text: &str,
        font_size: f32,
        options: TextLayoutOptions,
        request: &FontRequest,
    ) -> Result<Vec2, FontLoadError> {
        self.try_measure_text_with_request_and_options(text, font_size, options, request)
            .map(|measured| measured.bounds.size())
    }
    /// 按字体角色查询逻辑尺寸；兼容入口失败返回零，错误仍由共享服务锁存。
    pub fn measure_text_with_role(
        &mut self,
        text: &str,
        font_size: f32,
        max_width: Option<f32>,
        role: FontRole,
    ) -> Vec2 {
        self.try_measure_text_with_request_and_options(
            text,
            font_size,
            TextLayoutOptions {
                max_width,
                ..Default::default()
            },
            &FontRequest::role(role),
        )
        .map(|m| m.bounds.size())
        .unwrap_or(Vec2::ZERO)
    }
    /// 按字族链查询逻辑尺寸；不准备图集像素，失败返回零。
    pub fn measure_text_with_families(
        &mut self,
        text: &str,
        font_size: f32,
        max_width: Option<f32>,
        families: FontFamilyList,
    ) -> Vec2 {
        self.try_measure_text_with_request_and_options(
            text,
            font_size,
            TextLayoutOptions {
                max_width,
                ..Default::default()
            },
            &FontRequest::families(families),
        )
        .map(|m| m.bounds.size())
        .unwrap_or(Vec2::ZERO)
    }
    /// 读取逻辑布局缓存命中、未命中与当前条目数。
    pub fn text_layout_cache_stats(&self) -> (u64, u64, usize) {
        self.measurement.cache_stats()
    }
    /// 读取逻辑布局缓存计费字节与字形数量。
    pub fn text_layout_cache_memory(&self) -> (usize, usize) {
        self.measurement.cache_memory()
    }
    /// 显式退役逻辑缓存，独立于像素裁减和布局戳。
    pub fn trim_text_layout_cache(&self) {
        self.measurement.trim_cache();
    }
    /// 读取唯一逻辑 LRU 的条目、预算和可选采样投影驻留统计。
    pub fn logical_measurement_residency(&self) -> LogicalMeasurementResidency {
        self.measurement.residency()
    }
    /// 读取图集像素、字形条目与回滚日志的可观察容量；不把未知内部开销当零。
    pub fn memory_stats(&self) -> FontAtlasMemoryStats {
        FontAtlasMemoryStats {
            pixel_bytes: self.atlas.len(),
            pixel_capacity_bytes: self.atlas.capacity(),
            glyph_entries: self.glyphs.len(),
            glyph_entry_capacity: self.glyphs.capacity(),
            glyph_entry_storage_lower_bound_bytes: self
                .glyphs
                .capacity()
                .saturating_mul(std::mem::size_of::<(GlyphKey, GlyphInfo)>()),
            glyph_key_coordinate_capacity_bytes: self
                .glyphs
                .keys()
                .map(|key| key.instance.coordinates_bytes())
                .sum(),
            glyph_key_coordinate_owner_conservative_bytes: self
                .glyphs
                .keys()
                .map(|key| {
                    key.instance
                        .coordinates_conservative_bytes()
                        .unwrap_or(usize::MAX)
                })
                .fold(0usize, usize::saturating_add),
            opaque_glyph_bookkeeping_bytes: None,
            raster_journal_peak_bytes: self.raster_journal_peak_bytes,
            live_raster_journal_bytes: 0,
        }
    }

    pub(super) fn layout_text_with_request(
        &mut self,
        text: &str,
        font_size: f32,
        origin: Vec2,
        max_width: Option<f32>,
        request: &FontRequest,
    ) -> TextLayout {
        self.layout_text_with_request_and_options(
            text,
            font_size,
            origin,
            TextLayoutOptions {
                max_width,
                ..TextLayoutOptions::default()
            },
            request,
        )
    }

    /// 按完整请求和布局参数准备可绘制文本；失败返回携带错误的兼容布局，不可当作有效空文本。
    pub fn layout_text_with_request_and_options(
        &mut self,
        text: &str,
        font_size: f32,
        origin: Vec2,
        options: TextLayoutOptions,
        request: &FontRequest,
    ) -> TextLayout {
        let chain = self.manager.resolve_chain(request);
        self.layout_text_with_chain(text, font_size, origin, options, &chain)
    }

    /// 先逻辑测量，再整体准备字形采样；失败返回错误并锁存，禁止发布部分文本。
    pub fn try_layout_text_with_request_and_options(
        &mut self,
        text: &str,
        font_size: f32,
        origin: Vec2,
        options: TextLayoutOptions,
        request: &FontRequest,
    ) -> Result<TextLayout, FontLoadError> {
        let chain = self.manager.resolve_chain(request);
        let result = self.try_layout_text_with_chain(text, font_size, origin, options, &chain);
        if let Err(error) = &result {
            self.record_error(*error);
        }
        result
    }

    pub(super) fn layout_text_with_chain(
        &mut self,
        text: &str,
        font_size: f32,
        origin: Vec2,
        options: TextLayoutOptions,
        chain: &[FontId],
    ) -> TextLayout {
        match self.try_layout_text_with_chain(text, font_size, origin, options, chain) {
            Ok(layout) => layout,
            Err(error) => {
                self.record_error(error);
                TextLayout {
                    geometry: Default::default(),
                    origin,
                    bounds: Rect::from_min_max(origin, origin),
                    glyphs: Vec::new(),
                    version: self.texture_version(),
                    error: Some(error),
                }
            }
        }
    }

    pub(super) fn try_layout_text_with_chain(
        &mut self,
        text: &str,
        font_size: f32,
        origin: Vec2,
        options: TextLayoutOptions,
        chain: &[FontId],
    ) -> Result<TextLayout, FontLoadError> {
        // 强制字体的兼容调用方已经解析出精确的后备链。
        let measured = self
            .measurement_service()
            .try_measure_text_with_chain(text, font_size, options, chain)?;
        self.prepare_measured_text(&measured, origin)
    }
}
