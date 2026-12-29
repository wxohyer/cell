/// Error returned when a retained [`TextLayout`] can no longer be projected onto
/// the current [`FontAtlas`] pixels (e.g., atlas identity mismatch, latched font
/// error, or glyph rebuild failure).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FontProjectionError {
    StaleFontAtlas,
}

use super::*;

/// 通过静态分发为每个投影采样构造一个输出的私有接口。
pub(super) trait ProjectedUvProducer {
    type Output;
    fn produce(
        &mut self,
        sample: &measurement::PaintSample,
        uv_min: Vec2,
        uv_max: Vec2,
    ) -> Self::Output;
}
/// 在栈上静态选择现有两种输出的构造方式。
pub(super) trait MeasuredPaintOutput {
    type Value;
    const NEEDS_KEY: bool;
    fn make<const EMPTY_COORDINATES: bool>(
        &mut self,
        glyph: &measurement::MeasuredGlyph,
        rect: Rect,
        info: &GlyphInfo,
    ) -> Self::Value;
}
/// 构造公开 TextGlyph 的静态输出策略，保留来源 key 并应用调用原点。
pub(super) struct TextGlyphPaintOutput {
    pub(super) origin: Vec2,
}
impl MeasuredPaintOutput for TextGlyphPaintOutput {
    type Value = TextGlyph;
    const NEEDS_KEY: bool = true;
    #[inline(always)]
    fn make<const EMPTY_COORDINATES: bool>(
        &mut self,
        glyph: &measurement::MeasuredGlyph,
        rect: Rect,
        info: &GlyphInfo,
    ) -> TextGlyph {
        TextGlyph {
            rect: Rect::from_min_max(rect.min + self.origin, rect.max + self.origin),
            uv_min: info.uv_min,
            uv_max: info.uv_max,
            key: if EMPTY_COORDINATES {
                GlyphKey {
                    font_id: glyph.key.font_id,
                    source: glyph.key.source,
                    collection_index: glyph.key.collection_index,
                    glyph_index: glyph.key.glyph_index,
                    instance: glyph.key.instance.clone_with_proven_empty_coordinates(),
                }
            } else {
                glyph.key.clone()
            },
            logical_px: glyph.logical_px,
        }
    }
}
/// 直接构造绘制四边形的静态输出策略，不复制字形 key，只输出矩形和像素采样。
pub(super) struct PixelQuadPaintOutput {
    pub(super) origin: Vec2,
    pub(super) size: Vec2,
}
impl MeasuredPaintOutput for PixelQuadPaintOutput {
    type Value = (Rect, Vec2, Vec2);
    const NEEDS_KEY: bool = false;
    #[inline(always)]
    fn make<const EMPTY_COORDINATES: bool>(
        &mut self,
        _: &measurement::MeasuredGlyph,
        rect: Rect,
        info: &GlyphInfo,
    ) -> Self::Value {
        (
            Rect::from_min_max(rect.min + self.origin, rect.max + self.origin),
            Vec2::new(info.uv_min.x * self.size.x, info.uv_min.y * self.size.y),
            Vec2::new(info.uv_max.x * self.size.x, info.uv_max.y * self.size.y),
        )
    }
}
/// 同步借用测量结果与输出策略，把已验证投影样本转换为消费者输出。
pub(super) struct ProjectedPaintProducer<'a, O, const EMPTY_COORDINATES: bool> {
    pub(super) measured: &'a MeasuredText,
    pub(super) output: &'a mut O,
}
impl<O: MeasuredPaintOutput, const EMPTY_COORDINATES: bool> ProjectedUvProducer
    for ProjectedPaintProducer<'_, O, EMPTY_COORDINATES>
{
    type Output = O::Value;
    #[inline(always)]
    fn produce(
        &mut self,
        sample: &measurement::PaintSample,
        uv_min: Vec2,
        uv_max: Vec2,
    ) -> Self::Output {
        let glyph = &self.measured.glyphs[sample.glyph];
        let rect = glyph.paint_rect.expect("qualified paint glyph");
        let size = sample.pixel_max - sample.pixel_min;
        let info = GlyphInfo {
            uv_min,
            uv_max,
            size,
            slot_x: sample.pixel_min.x as u32,
            slot_y: sample.pixel_min.y as u32,
            slot_width: size.x as u32,
            slot_height: size.y as u32,
            last_used_frame: 0,
        };
        self.output.make::<EMPTY_COORDINATES>(glyph, rect, &info)
    }
}

impl FontAtlas {
    /// 把已有逻辑结果准备为当前图集上的绘制布局；只有完整采样资格匹配才复用投影。
    #[doc(hidden)]
    pub fn prepare_measured_text(
        &mut self,
        measured: &MeasuredText,
        origin: Vec2,
    ) -> Result<TextLayout, FontLoadError> {
        let cached = self.cached_measured_output(measured, TextGlyphPaintOutput { origin });
        let mut glyphs = match cached {
            Ok(Some(glyphs)) => {
                return Ok(TextLayout {
                    geometry: measured.geometry.clone(),
                    origin,
                    bounds: Rect::from_min_max(
                        measured.bounds.min + origin,
                        measured.bounds.max + origin,
                    ),
                    glyphs,
                    version: self.texture_version(),
                    error: None,
                });
            }
            Ok(None) => Vec::new(),
            Err(error) => {
                self.record_error(error);
                return Err(error);
            }
        };
        self.prepare_measured_pixels(measured)?;
        glyphs
            .try_reserve_exact(measured.glyphs.len())
            .map_err(|_| FontLoadError::Allocation)?;
        for glyph in &measured.glyphs {
            let Some(rect) = glyph.paint_rect else {
                continue;
            };
            let info = &self.glyphs[&glyph.key];
            if info.size.x == 0.0 || info.size.y == 0.0 {
                continue;
            }
            glyphs.push(TextGlyph {
                rect: Rect::from_min_max(rect.min + origin, rect.max + origin),
                uv_min: info.uv_min,
                uv_max: info.uv_max,
                key: glyph.key.clone(),
                logical_px: glyph.logical_px,
            });
        }
        self.publish_measured_projection(measured);
        Ok(TextLayout {
            geometry: measured.geometry.clone(),
            origin,
            bounds: Rect::from_min_max(measured.bounds.min + origin, measured.bounds.max + origin),
            glyphs,
            version: self.texture_version(),
            error: None,
        })
    }
    /// 生产图集尺寸为二的幂，倒数在 f32 中可精确表示；
    /// 因此乘法与除法结果位一致，包括下溢。私有/非二次幂尺寸仍走原除法路径。
    // 调用者先以可失败方式预留全部输出槽。两个 slice-map 分支
    // 都恰好为每个采样产生一个值，不引入中间分配。
    #[inline]
    pub(super) fn for_each_projected_uv<C: ProjectedUvProducer>(
        samples: &[measurement::PaintSample],
        dimensions: (u32, u32),
        context: &mut C,
        values: &mut Vec<C::Output>,
    ) {
        let size = Vec2::new(dimensions.0 as f32, dimensions.1 as f32);
        if dimensions.0.is_power_of_two()
            && dimensions.1.is_power_of_two()
            && dimensions.0 <= 8192
            && dimensions.1 <= 8192
        {
            // 每轴只在字形循环外计算一次倒数；资格判断在循环外，
            // 两个完整循环各自处理对应分支，不做逐字形判断。
            let inverse = Vec2::new(1.0 / size.x, 1.0 / size.y);
            values.extend(samples.iter().map(move |sample| {
                C::produce(
                    context,
                    sample,
                    Vec2::new(
                        sample.pixel_min.x * inverse.x,
                        sample.pixel_min.y * inverse.y,
                    ),
                    Vec2::new(
                        sample.pixel_max.x * inverse.x,
                        sample.pixel_max.y * inverse.y,
                    ),
                )
            }));
        } else {
            values.extend(samples.iter().map(move |sample| {
                C::produce(
                    context,
                    sample,
                    Vec2::new(sample.pixel_min.x / size.x, sample.pixel_min.y / size.y),
                    Vec2::new(sample.pixel_max.x / size.x, sample.pixel_max.y / size.y),
                )
            }));
        }
    }
    /// 仅在原投影通过完整资格门禁后调用。输出 Vec 已预留；
    /// 模式只选择一次，不对每个字形重复判断。
    #[inline]
    pub(super) fn extend_qualified_projection_output<O: MeasuredPaintOutput>(
        measured: &MeasuredText,
        projection: &measurement::PaintProjection,
        dimensions: (u32, u32),
        output: &mut O,
        values: &mut Vec<O::Value>,
    ) {
        if O::NEEDS_KEY && projection.all_sample_coordinates_empty {
            let mut context = ProjectedPaintProducer::<_, true> { measured, output };
            Self::for_each_projected_uv(&projection.samples, dimensions, &mut context, values);
        } else {
            let mut context = ProjectedPaintProducer::<_, false> { measured, output };
            Self::for_each_projected_uv(&projection.samples, dimensions, &mut context, values);
        }
    }
    /// 命中时从已具资格的条目直接构造消费者输出。
    /// 未命中则丢弃局部输出：扩容可能重归一化全部缓存 UV，
    /// 必须先完成普通批处理，才能返回任何可绘制结果。
    pub(super) fn cached_measured_output<O: MeasuredPaintOutput>(
        &mut self,
        measured: &MeasuredText,
        mut output: O,
    ) -> Result<Option<Vec<O::Value>>, FontLoadError> {
        self.validate_measured_stamp(measured)?;
        let dimensions = (self.width, self.height);
        let current_frame = self.frame_index;
        if let Some(values) = self.measurement.with_paint_projection(
            measured,
            self.paint_qualification(measured),
            &self.manager,
            |projection| {
                let mut values = Vec::new();
                values
                    .try_reserve_exact(projection.samples.len())
                    .map_err(|_| FontLoadError::Allocation)?;
                Self::extend_qualified_projection_output(
                    measured,
                    projection,
                    dimensions,
                    &mut output,
                    &mut values,
                );
                Ok(values)
            },
        )? {
            for glyph in &measured.glyphs {
                if glyph.paint_rect.is_some()
                    && let Some(info) = self.glyphs.get_mut(&glyph.key)
                {
                    info.last_used_frame = current_frame;
                }
            }
            return Ok(Some(values));
        }
        let mut values = Vec::new();
        values
            .try_reserve_exact(measured.glyphs.len())
            .map_err(|_| FontLoadError::Allocation)?;
        for glyph in &measured.glyphs {
            let Some(rect) = glyph.paint_rect else {
                continue;
            };
            let expected = self.measured_glyph_dimensions(rect)?;
            self.validate_glyph_source(&glyph.key)?;
            let Some(info) = self.glyphs.get_mut(&glyph.key) else {
                return Ok(None);
            };
            if info.size != Vec2::new(expected.0 as f32, expected.1 as f32) {
                return Err(FontLoadError::AtlasDimensions);
            }
            info.last_used_frame = current_frame;
            if info.size.x != 0.0 && info.size.y != 0.0 {
                values.push(output.make::<false>(glyph, rect, info));
            }
        }
        self.publish_measured_projection(measured);
        Ok(Some(values))
    }
    pub(super) fn paint_qualification(
        &self,
        measured: &MeasuredText,
    ) -> measurement::PaintQualification {
        let version = self.texture_version();
        measurement::PaintQualification {
            stamp: measured.stamp,
            atlas: version.identity,
            content_epoch: version.content_epoch,
            limits: self.limits,
        }
    }
    /// 可选派生载荷：分配/预算拒绝不影响已经成功的普通绘制。
    /// 不保留后端、图集或位图拥有者。
    pub(super) fn publish_measured_projection(&self, measured: &MeasuredText) {
        let qualification = self.paint_qualification(measured);
        let Some(budget) = self.measurement.projection_budget(measured, qualification) else {
            return;
        };
        let Some(minimum) = measured
            .glyphs
            .len()
            .checked_mul(std::mem::size_of::<measurement::PaintSample>())
        else {
            return;
        };
        if minimum > budget {
            return;
        }
        let mut samples = Vec::new();
        if samples.try_reserve_exact(measured.glyphs.len()).is_err() {
            return;
        }
        let mut sources = Vec::new();
        let mut all_sample_coordinates_empty = true;
        let size = Vec2::new(self.width as f32, self.height as f32);
        for (index, glyph) in measured.glyphs.iter().enumerate() {
            if glyph.paint_rect.is_none() {
                continue;
            }
            let Some(info) = self.glyphs.get(&glyph.key) else {
                return;
            };
            let source = measurement::PaintSource {
                font: FontId(glyph.key.font_id),
                source: glyph.key.source,
                collection_index: glyph.key.collection_index,
            };
            if !sources.contains(&source) {
                if sources.try_reserve(1).is_err() {
                    return;
                }
                sources.push(source);
            }
            if info.size.x == 0.0 || info.size.y == 0.0 {
                continue;
            }
            measurement::PaintProjection::include_sample_coordinates(
                &mut all_sample_coordinates_empty,
                &glyph.key,
            );
            samples.push(measurement::PaintSample {
                glyph: index,
                pixel_min: Vec2::new(info.uv_min.x * size.x, info.uv_min.y * size.y),
                pixel_max: Vec2::new(info.uv_max.x * size.x, info.uv_max.y * size.y),
            });
        }
        let projection = measurement::PaintProjection {
            qualification,
            samples,
            sources,
            all_sample_coordinates_empty,
        };
        if projection
            .payload_bytes()
            .is_none_or(|bytes| bytes > budget)
        {
            return;
        }
        self.measurement.publish_projection(measured, projection);
    }
    pub(super) fn validate_measured_stamp(
        &self,
        measured: &MeasuredText,
    ) -> Result<(), FontLoadError> {
        if let Some(error) = self.last_error() {
            return Err(error);
        }
        if measured.stamp != self.measurement_stamp() {
            return Err(FontLoadError::Invalid("measured text stamp is stale"));
        }
        Ok(())
    }
    pub(super) fn prepare_measured_pixels(
        &mut self,
        measured: &MeasuredText,
    ) -> Result<(), FontLoadError> {
        let result = (|| {
            self.validate_measured_stamp(measured)?;
            let scale = self.scale_factor;
            let max_dimension = self.limits.max_dimension;
            let requests = measured.glyphs.iter().filter_map(|glyph| {
                glyph.paint_rect.map(|rect| {
                    Self::glyph_dimensions_at_scale(rect, scale, max_dimension)
                        .map(|size| (&glyph.key, Some(size)))
                })
            });
            self.prepare_glyph_pixels(requests)
        })();
        if let Err(error) = result {
            self.record_error(error);
        }
        result
    }
    pub(super) fn validate_glyph_source(&self, key: &GlyphKey) -> Result<(), FontLoadError> {
        if !self
            .manager
            .matches_source(FontId(key.font_id), key.source, key.collection_index)
        {
            return Err(FontLoadError::Invalid(
                "retained glyph font source identity changed",
            ));
        }
        Ok(())
    }
    pub(super) fn measured_glyph_dimensions(
        &self,
        rect: Rect,
    ) -> Result<(usize, usize), FontLoadError> {
        Self::glyph_dimensions_at_scale(rect, self.scale_factor, self.limits.max_dimension)
    }
    pub(super) fn glyph_dimensions_at_scale(
        rect: Rect,
        scale: f32,
        max_dimension: u32,
    ) -> Result<(usize, usize), FontLoadError> {
        let width = rect.width() * scale;
        let height = rect.height() * scale;
        if ![
            rect.min.x, rect.min.y, rect.max.x, rect.max.y, width, height,
        ]
        .iter()
        .all(|n| n.is_finite())
            || width < 0.0
            || height < 0.0
            || width > max_dimension as f32
            || height > max_dimension as f32
        {
            return Err(FontLoadError::AtlasDimensions);
        }
        Ok((width.round() as usize, height.round() as usize))
    }
    /// 整段测量结果准备完毕后才最终确定像素坐标。
    #[doc(hidden)]
    pub fn measured_pixel_quads(
        &mut self,
        measured: &MeasuredText,
        origin: Vec2,
    ) -> Result<Vec<(Rect, Vec2, Vec2)>, FontLoadError> {
        let size = Vec2::new(self.width as f32, self.height as f32);
        let cached = self.cached_measured_output(measured, PixelQuadPaintOutput { origin, size });
        match cached {
            Ok(Some(output)) => return Ok(output),
            Ok(None) => {}
            Err(error) => {
                self.record_error(error);
                return Err(error);
            }
        }
        self.prepare_measured_pixels(measured)?;
        let size = Vec2::new(self.width as f32, self.height as f32);
        let mut output = Vec::new();
        output
            .try_reserve_exact(measured.glyphs.len())
            .map_err(|_| FontLoadError::Allocation)?;
        for glyph in &measured.glyphs {
            let Some(rect) = glyph.paint_rect else {
                continue;
            };
            let info = &self.glyphs[&glyph.key];
            if info.size.x == 0.0 || info.size.y == 0.0 {
                continue;
            }
            output.push((
                Rect::from_min_max(rect.min + origin, rect.max + origin),
                Vec2::new(info.uv_min.x * size.x, info.uv_min.y * size.y),
                Vec2::new(info.uv_max.x * size.x, info.uv_max.y * size.y),
            ));
        }
        self.publish_measured_projection(measured);
        Ok(output)
    }

    /// 将保留布局解析为像素采样坐标。
    /// 调用者可平移几何而不丢失栅格来源；图集重置后按当前设备倍率重建引用字形。
    #[doc(hidden)]
    pub fn layout_pixel_uvs(
        &mut self,
        layout: &TextLayout,
    ) -> Result<Vec<(Vec2, Vec2)>, FontProjectionError> {
        self.with_layout_pixel_uvs(layout, |view| view.collect())
    }

    /// 全部字体源与重建失败都发生在唯一的同步消费者调用前。
    #[doc(hidden)]
    pub fn with_layout_pixel_uvs<T>(
        &mut self,
        layout: &TextLayout,
        consume: impl for<'uv> FnOnce(LayoutPixelUvView<'uv>) -> T,
    ) -> Result<T, FontProjectionError> {
        if self.last_error().is_some() {
            return Err(FontProjectionError::StaleFontAtlas);
        }
        if let Some(error) = layout.error {
            self.record_error(error);
            return Err(FontProjectionError::StaleFontAtlas);
        }
        if layout.version.identity != self.texture_version().identity {
            return Err(FontProjectionError::StaleFontAtlas);
        }
        let mut last_validated: Option<(FontId, uuid::Uuid, u32)> = None;
        for glyph in &layout.glyphs {
            let identity = (
                FontId(glyph.key.font_id),
                glyph.key.source,
                glyph.key.collection_index,
            );
            if last_validated == Some(identity) {
                continue;
            }
            if let Err(error) = self.validate_glyph_source(&glyph.key) {
                self.record_error(error);
                return Err(FontProjectionError::StaleFontAtlas);
            }
            last_validated = Some(identity);
        }
        if layout.version.content_epoch == self.texture_version().content_epoch {
            let current_frame = self.frame_index;
            for glyph in &layout.glyphs {
                if let Some(info) = self.glyphs.get_mut(&glyph.key) {
                    info.last_used_frame = current_frame;
                }
            }
            let (w, h) = layout.version.dimensions;
            let size = Vec2::new(w as f32, h as f32);
            return Ok(consume(LayoutPixelUvView::SameEpoch {
                glyphs: &layout.glyphs,
                size,
            }));
        }
        let keys = layout
            .glyphs
            .iter()
            .map(|glyph| {
                let instance = glyph
                    .key
                    .instance
                    .with_ppem(glyph.logical_px * self.scale_factor)
                    .map_err(backend_error)?;
                Ok(GlyphKey {
                    instance,
                    ..glyph.key.clone()
                })
            })
            .collect::<Result<Vec<_>, FontLoadError>>()
            .map_err(|error| {
                self.record_error(error);
                FontProjectionError::StaleFontAtlas
            })?;
        if let Err(error) = self.prepare_glyph_pixels(keys.iter().map(|key| Ok((key, None)))) {
            self.record_error(error);
            return Err(FontProjectionError::StaleFontAtlas);
        }
        let size = Vec2::new(self.width as f32, self.height as f32);
        let mut uvs = keys
            .iter()
            .map(|key| {
                let glyph = &self.glyphs[key];
                (
                    Vec2::new(glyph.uv_min.x * size.x, glyph.uv_min.y * size.y),
                    Vec2::new(glyph.uv_max.x * size.x, glyph.uv_max.y * size.y),
                )
            })
            .collect();
        drop(keys);
        Ok(consume(LayoutPixelUvView::Rebuilt {
            glyphs: &layout.glyphs,
            uvs: &mut uvs,
        }))
    }
}
