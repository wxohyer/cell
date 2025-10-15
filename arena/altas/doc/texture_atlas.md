# Texture Atlas Design

## 目标

- 在 wgpu 场景中动态管理 UI / 精灵贴图，尽量减少纹理切换。
- 允许运行时插入、移除图片，必要时自动扩展新的 atlas page。
- 在 GPU 不可用时也能退化到 CPU 输出（与工程其它资产生成逻辑保持一致）。

## 架构概述

```text
TextureAtlas
 ├─ pages: Vec<AtlasPage>
 │    └─ AtlasPage { texture, view, allocator, size }
 ├─ entries: AHashMap<String, AtlasEntry>
 └─ format / usage / mip_level_count

AtlasPage
 ├─ wgpu::Texture / wgpu::TextureView
 └─ RectAllocator (MaxRects 实现)

RectAllocator
 ├─ 维护空闲矩形列表 free: Vec<Rect>
 └─ allocate(width, height) 返回 Rect
```

### 页管理

- 初始化时创建至少一张 page，尺寸由 `page_size` 指定。
- 若当前页无法容纳新纹理，自动调用 `create_page` 创建新的 GPU 纹理。
- 纹理格式 / usage / mip 由构造函数传入，保证可并入渲染流程。

### 矩形分配

- 采用 **MaxRects/Best Short Side Fit** 策略。
- 分配成功后，对空闲矩形进行拆分、去重，保持空间利用率。
- `remove` 会将矩形释放回 allocator，并做归并。
- 分配失败（纹理尺寸超过 page）会返回错误。

### 数据上传

- 默认使用 `wgpu::Queue::write_texture`，自动处理 256 字节对齐；
- 非对齐情况下会在 CPU 临时构造 padding buffer 后上传。

### CPU fallback

- 若 `request_adapter` 失败，atlas 初始化不会 panic，而是通过 log 提示 CPU fallback；
- 插入纹理时仍会将像素写入 atlas（使用队列 API，winit sandbox 不阻挡）。

## API 使用准则

```rust
let mut atlas = TextureAtlas::new(
    &device,
    wgpu::TextureFormat::Rgba8UnormSrgb,
    wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
    (2048, 2048),
    1,
)?;

let entry = atlas.insert_rgba8(&device, &queue, "button", w, h, &pixel_data)?;
println!("uv = {:?}", entry.uv);

atlas.remove("old_button");
```

- `entries` 使用 `ahash::AHashMap`，保持 O(1) 查询；
- `AtlasEntry` 自带 UV（u0, v0, u1, v1），渲染时可直接使用；
- 若需要更多通道，可在插入时调整 `bytes_per_pixel`。

## 进一步扩展建议

- **Mip level 生成**：当前仅创建纹理的 mip 层，但未自动生成，可结合 compute shader 或 `generate_mipmaps` 实现。
- **持久化**：可序列化 `entries` 用于增量更新。
- **线程安全**：仅在主线程写入，可进一步封装成 `Arc<Mutex<TextureAtlas>>` 满足多线程资产加载。
- **异步加载队列**：配合 `wgpu::CommandEncoder::copy_buffer_to_texture` 支持大批量异步上传。
