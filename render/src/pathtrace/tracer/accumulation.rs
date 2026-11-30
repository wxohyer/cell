//! 固定页表只管理工作累积；全局像素编号、场景 buffer 和采样序列不随页改变。
use super::*;

#[cfg(all(test, not(target_arch = "wasm32")))]
mod gpu_tests;

const PAGE_BYTE_LIMIT: u64 = 96 * 1024 * 1024;
pub(super) const MAX_PAGES: usize = 64;

pub(super) struct AccumulationPage {
    pub first_pixel: u32,
    pub pixel_capacity: u32,
    pub storage: ManagedBuffer,
    pub publication_uniform: Option<ManagedBuffer>,
}

/// The bounded table is inline in PathTracer and included by its typed CPU layout.
pub(super) struct AccumulationPages {
    pages: [Option<AccumulationPage>; MAX_PAGES],
    len: usize,
    pixels_per_page: u32,
    capacity: u32,
}

pub(super) struct AccumulationSlice<'a> {
    pub buffer: &'a wgpu::Buffer,
    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub lease: &'a ResourceLease,
    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub first_pixel: u32,
    pub local_pixel: u32,
    pub pixel_count: u32,
}

fn page_pixels(binding_limit: u64, buffer_limit: u64) -> Result<u32, String> {
    let bytes = PAGE_BYTE_LIMIT.min(binding_limit).min(buffer_limit);
    let pixels = bytes / ACCUMULATION_PIXEL_BYTES as u64;
    if pixels == 0 {
        return Err("Device cannot bind one accumulation pixel".into());
    }
    Ok(pixels as u32)
}

fn page_count(pixels: u32, per_page: u32) -> Result<usize, String> {
    if pixels == 0 || per_page == 0 {
        return Err("Accumulation dimensions must be nonzero".into());
    }
    let count = pixels.div_ceil(per_page) as usize;
    if count > MAX_PAGES {
        return Err("Accumulation exceeds the bounded page table for this device".into());
    }
    Ok(count)
}

impl AccumulationPages {
    /// Pure admission of the page shape, before any scene or image GPU allocation.
    pub fn plan(limits: &wgpu::Limits, pixels: u32) -> Result<Self, String> {
        let pixels_per_page = page_pixels(
            limits.max_storage_buffer_binding_size,
            limits.max_buffer_size,
        )?
        .min(
            limits
                .max_compute_workgroups_per_dimension
                .saturating_mul(64),
        );
        page_count(pixels, pixels_per_page)?;
        Ok(Self {
            pages: std::array::from_fn(|_| None),
            len: 0,
            pixels_per_page,
            capacity: 0,
        })
    }

    pub fn ensure_capacity(
        &mut self,
        domain: &DeviceResources,
        consumer: &ConsumerLease,
        pixels: u32,
    ) -> Result<(), String> {
        let count = page_count(pixels, self.pixels_per_page)?;
        if pixels <= self.capacity {
            return Ok(());
        }
        // 全部新页准入成功后才替换。保留完整旧页，只扩容不足的尾页。
        let mut replacements: [Option<AccumulationPage>; MAX_PAGES] = std::array::from_fn(|_| None);
        for (index, replacement) in replacements[..count].iter_mut().enumerate() {
            let first_pixel = index as u32 * self.pixels_per_page;
            let pixel_capacity = (pixels - first_pixel).min(self.pixels_per_page);
            if self.pages[index]
                .as_ref()
                .is_some_and(|page| page.pixel_capacity >= pixel_capacity)
            {
                continue;
            }
            let storage = allocate_buffer(
                domain,
                consumer,
                pixel_capacity as u64 * ACCUMULATION_PIXEL_BYTES as u64,
                wgpu::BufferUsages::STORAGE
                    | wgpu::BufferUsages::COPY_SRC
                    | wgpu::BufferUsages::COPY_DST,
                ResourceClass::ViewTarget,
                "raytrace HDR accumulation page",
            )?;
            *replacement = Some(AccumulationPage {
                first_pixel,
                pixel_capacity,
                storage,
                publication_uniform: None,
            });
        }
        for (index, replacement) in replacements[..count].iter_mut().enumerate() {
            if let Some(page) = replacement.take() {
                self.pages[index] = Some(page);
            }
        }
        self.len = count;
        let last = self.page(count - 1);
        self.capacity = last.first_pixel + last.pixel_capacity;
        Ok(())
    }

    pub fn page_index(&self, pixel: u32) -> usize {
        (pixel / self.pixels_per_page) as usize
    }

    pub fn page(&self, index: usize) -> &AccumulationPage {
        self.pages[index]
            .as_ref()
            .expect("admitted accumulation page")
    }

    pub fn page_mut(&mut self, index: usize) -> &mut AccumulationPage {
        self.pages[index]
            .as_mut()
            .expect("admitted accumulation page")
    }

    pub fn active(&self, pixels: u32) -> impl Iterator<Item = &AccumulationPage> {
        self.pages[..self.len]
            .iter()
            .flatten()
            .take_while(move |page| page.first_pixel < pixels)
    }

    pub fn clear_publication_uniforms(&mut self) {
        for page in self.pages[..self.len].iter_mut().flatten() {
            page.publication_uniform = None;
        }
    }

    pub fn slice(
        &self,
        first_pixel: u32,
        max_pixels: u32,
        image_pixels: u32,
    ) -> Result<AccumulationSlice<'_>, String> {
        if max_pixels == 0 || first_pixel >= image_pixels || image_pixels > self.capacity {
            return Err("Invalid accumulation slice".into());
        }
        let page = self.page(self.page_index(first_pixel));
        let local_pixel = first_pixel - page.first_pixel;
        Ok(AccumulationSlice {
            buffer: &page.storage.buffer,
            #[cfg(all(test, not(target_arch = "wasm32")))]
            lease: &page.storage.lease,
            #[cfg(all(test, not(target_arch = "wasm32")))]
            first_pixel,
            local_pixel,
            pixel_count: max_pixels
                .min(image_pixels - first_pixel)
                .min(page.pixel_capacity - local_pixel),
        })
    }

    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub fn single_buffer(&self) -> &wgpu::Buffer {
        assert_eq!(
            self.len, 1,
            "historical raw fixture requires one accumulation page"
        );
        &self.page(0).storage.buffer
    }
}

impl PathTracer {
    pub(super) fn accumulation_slice(
        &self,
        first_pixel: u32,
        max_pixels: u32,
    ) -> Result<AccumulationSlice<'_>, String> {
        self.accumulation
            .slice(first_pixel, max_pixels, self.width * self.height)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_shape_supports1080p_with_default_binding_and_bounds_its_table() {
        let per_page = page_pixels(128 * 1024 * 1024, 256 * 1024 * 1024).unwrap();
        assert_eq!(per_page, 1_048_576);
        assert_eq!(page_count(1920 * 1080, per_page).unwrap(), 2);
        // 页数可表示不等于工作集/展示 binding 已准入；默认预算仍拒绝 4K。
        assert_eq!(page_count(3840 * 2160, per_page).unwrap(), 8);
        assert_eq!(page_pixels(4096, 1024).unwrap(), 10);
        assert!(page_pixels(95, u64::MAX).is_err());
        assert!(page_count(0, per_page).is_err());
        assert!(page_count(65, 1).is_err());
        assert_eq!(page_count(64, 1).unwrap(), MAX_PAGES);
        assert!(
            std::mem::size_of::<AccumulationPages>()
                >= MAX_PAGES * std::mem::size_of::<Option<AccumulationPage>>()
        );
    }
}
