# 课件特效 GPU 绘制

`render::effects` 消费 `cell_3d::effects::EffectFrame`，不推进时间、不模拟、不中途查询
项目或读取文件。路径、弹道、年龄曲线和动画相位全部由共享 CPU 内核求值。

## 正式入口

宿主为每个效果提供 `EffectRenderInput { instance_id, frame, resources }`，一次 `prepare`
合并 Scene 中全部实例，使用同一 `EffectCamera` 稳定地由远及近排序。不同实例的 LocalId
资源命名空间隔离；相同深度按实例 ID、粒子出生 ID 或表面 ID 排序。相邻且纹理、几何、
混合模式相同的记录才合并实例 draw，不能按材质重排而破坏透明顺序。

```rust,ignore
let basis = orbit.basis();
let prepared = effects.prepare_managed(&inputs, EffectCamera {
    scene: camera, right: basis.right, up: basis.up,
})?;
prepared.pin_frame(frame_pins)?;
scene.encode_with_linear_overlay(
    view, encoder, target, camera, clear, Some(environment),
    |pass| effects.encode(&prepared, pass),
)?;
```

Scene 编辑器使用 `encode_with_editor_and_linear_overlay` 同时保留现有变换预览、高亮和
Gizmo。预览页面使用普通线性 overlay。prepare 失败时保留上一完整 sample；encode 不分配、
不上传、不提交，重复 encode 不改变画面。相机与 `StaticSceneRenderer` 必须一致。

正式宿主通过 `EffectRenderer::with_consumer(DeviceResources, limits, consumer)` 接入窗口设备，
与所属 Scene 或 Asset 共享工作集消费者。`EffectRenderResources` 接收已授权的 decoded Arc，
并通过 `verified_textures` / `verified_primitives` 保留规范解码器密封指纹；renderer 检查
对应 child Arc，错误对应关系在 GPU 分配前拒绝。完整 AssetRef/节点/primitive 授权仍在宿主。
静态 primitive 使用原 UV0，不使用源材质、不重复套原节点的 world transform，不支持蒙皮。
设备共池按内容及 GPU 表示共享，不依赖 Arc 地址。规范纹理的完整 mip 链与 Static Mesh
共享同一 RGBA8 sRGB/linear 表示；图集仍仅采样 LOD 0。未提供规范包装的兼容输入按
像素/几何内容生成独立键。FX 代理的 20 B 顶点布局不与 Mesh 的不同布局混用。

## 颜色、深度与表面

贴图粒子使用相机 right/up 构建正方形 billboard。代理表面支持 XY quad、无端盖 Y 轴圆柱壳、
带 UV0 的静态 Model primitive；全部双面。柱体的 center/top/bottom pivot 和 UV 缝保持规格。

统一管线输出线性预乘颜色到 `Rgba16Float`，读 `Depth32Float`，不写深度。Alpha 模式使用
`One / OneMinusSrcAlpha`，additive 使用 `One / One`；只写 RGB，保持宿主目标 alpha。
源 RGBA8 straight-alpha 颜色以 `Rgba8UnormSrgb` 上传，硬件解码一次，alpha 保持线性。

UV scale/rotation/scroll 在帧单元内部执行，repeat/clamp 后映射到当前格首末 texel 中心。
图集按左上原点逐行编号，限制采样 LOD 0；没有 mip 跨帧混色或 CPU 重新烘焙。padding 是
源图已有的填充像素；非法网格、越界帧或内容区为空都会拒绝。

此 overlay 位于既有透明 Mesh 之后。与不透明/遮罩场景遮挡正确；透明玻璃、交叉烟片、
高斯 splat 与所有透明模型的全局交织排序不在本版承诺内。没有 OIT、体积或 soft particles。

## 预算和释放

默认同次准备最多 8 实例、16,384 粒子、32 表面，每实例另限 4,096 粒子、4 表面。
每实例使用纹理最多 32 个、64 MiB；纹理最长边 2,048，每个 renderer 最多 256 个，GPU 逻辑驻留 128 MiB；代理几何 8 MiB，单个静态代理最多
20,000 三角形；每个 PreparedEffects 的实例和相机 buffer 合计最多 4 MiB。
managed 路径在创建 GPU 对象前统一预留本批完整静态资源及相机/实例数据；纹理按完整
mip 链计费。物理数据在设备计一次，每个消费者计自己的工作集。旧 prepared 和提交帧
持有租约时不可驱逐。Queue 写入由独立上传提交保活，即使后续没有绘制也不能提前释放。
`clear_unused` 仅释放没有 prepared/提交租约的缓存；失败准备保留旧帧。

每个 prepared frame 持有自身不可变实例/相机 buffer，避免新的 prepare 覆盖在用旧帧；
每个 managed prepared 的相机/实例 buffer 同时计入设备和消费者预算，绘制提交必须
调用 `PreparedEffects::pin_frame`。驱动内部 staging 的实际开销仍不等于逻辑驻留计数。
旧 `new(device)` / `prepare(queue, ...)` 仅为兼容入口，不具备跨视图设备预算保证。
managed构造不创建GPU对象。首次有效prepare按实际Alpha/Additive需求准备共享支持包和管线，
连同本批源数据一起准入；Prepared持有并pin辅助租约，encode零分配。支持包包含2个BGL、
sampler、shader及pipeline layout（一个固定组合账目），blend管线各自计账；
`shared_auxiliary_stats`另报实际对象创建数，驱动未知字节仍不虚构。
`stats` 是提交/上传字节与 draw 数，不代表 GPU 时间或屏幕可见粒子数。

## 验证

```sh
cargo test --locked -p render --lib effects::tests
cargo test --locked -p render --test effects_gpu -- --nocapture
cargo check --locked -p render --target wasm32-unknown-unknown
```

GPU 回归实际回读线性 HDR，覆盖 sRGB 解码、alpha/additive、目标 alpha 保留、不透明深度
遮挡、乱序输入稳定排序、重复准备资源复用、旧帧不可变、atlas UV 约束和预算/失败后释放。
同一异步测试体可在 wasm 浏览器运行，但 native 通过及 wasm 编译不表示浏览器视觉验收通过。

2026-09-13 本批验证：两项定向 CPU 回归通过；`effects_gpu` 在 Apple M4 / Metal 上实际执行
1 项并通过，回读覆盖上述三种代理/粒子输出。测试总耗时包含 Adapter 初始化、管线创建和
同步回读，不能据此声称达到每帧 CPU/GPU 性能目标；真实 Cell 项目播放和浏览器视觉仍单列验收。
生产 `render` 的 `wasm32-unknown-unknown` 目标检查通过；尚未在浏览器执行本项 GPU 测试。
