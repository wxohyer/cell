# 课件特效 GPU 绘制

`render::effects` 消费 `cell_3d::effects::EffectFrame`，不推进时间、不模拟、不中途查询
项目或读取文件。路径、弹道、年龄曲线和动画相位全部由共享 CPU 内核求值。

## 正式入口

宿主为每个效果提供 `EffectRenderInput { instance_id, frame, resources }`，一次 `prepare_managed_with_budget`
合并 Scene 中全部实例，使用同一 `EffectCamera` 稳定地由远及近排序。不同实例的 LocalId
资源命名空间隔离；相同深度按实例 ID、粒子出生 ID 或表面 ID 排序。相邻且纹理、几何、
混合模式相同的记录才合并实例 draw，不能按材质重排而破坏透明顺序。

```rust,ignore
let basis = orbit.basis();
let candidate = effects.prepare_managed_with_budget(&inputs, EffectCamera {
    scene: camera, right: basis.right, up: basis.up,
}, frame.resources)?;
if let Some(prepared) = candidate {
    // 接受与该FX相同的机械姿态、相机及时间样本，再替换旧prepared。
    accept_sample(prepared);
}
accepted.pin_frame(frame.pins)?;
scene.encode_with_linear_overlay(
    view, frame.encoder,
    StaticSceneFrame { target, camera: accepted_camera, clear },
    Some(environment),
    |pass| effects.encode(&accepted, pass),
)?;
// Host在全部producer结束后才执行一次共享上传pump。
```

Scene 编辑器使用 `encode_with_editor_and_linear_overlay` 同时保留现有变换预览、高亮和
Gizmo。预览页面使用普通线性 overlay。`Ok(None)`表示静态GPU源尚未Ready或当前帧动态余额不足，
不代表空特效；caller保留上一接受的机械姿态、FX、相机与时间组合，首次可先显示无FX场景。
失败同样不替换旧sample。encode不分配、不上传、不提交；相机与`StaticSceneRenderer`必须一致。
`cpu_preparation_pending()`及`budget_deferred()`汇入Host的FrameDemand；单项超过整帧上限是错误，
不能无限延期。`resource_warnings()`按实例报告坏资源，合法实例仍可准备；授权和来源身份仍归宿主。

正式宿主通过 `EffectRenderer::with_consumer(DeviceResources, limits, consumer)` 接入窗口设备，
与所属 Scene 或 Asset 共享工作集消费者。`EffectRenderResources` 接收已授权的 decoded Arc，
并通过 `verified_textures` / `verified_primitives` 保留规范解码器密封指纹；renderer 检查
对应 child Arc，错误对应关系在 GPU 分配前拒绝。完整 AssetRef/节点/primitive 授权仍在宿主。
静态 primitive 使用原 UV0，不使用源材质、不重复套原节点的 world transform，不支持蒙皮。
设备共池按内容及 GPU 表示共享，不依赖 Arc 地址。规范纹理的完整 mip 链与 Static Mesh
共享同一 RGBA8 sRGB/linear 表示；图集仍仅采样 LOD 0。未提供规范包装的兼容输入按
像素/几何内容生成独立键，不伪造Verified包装。plain sRGB图使用真实dual视图的独立v2表示。
FX代理的20 B顶点布局不与Mesh的不同布局混用。

正式路径按PhysicalKey保留源上传，时间或相机变化不重启同一上传。规范纹理保留原mip Arc，
plain纹理有界验证/哈希但不复制整个RGBA分配。proxy按共享CPU额度增量打包，多个视图复用同一pack；
队列在Host帧额度内分块复制，完整fence完成后才adopt到typed pool。
`cancel_pending_uploads()`或Drop只释放本消费者请求，其他消费者及已提交复制仍正常完成。
数据验证和plain哈希仍受原有输入规模限制，不能将packing字节上限表述成全部CPU耗时上限。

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
高斯 splat 与所有透明模型的全局交织排序不在本版承诺内。没有 OIT 或 soft particles。

## 有限解析体积

Effect 资源可包含有预算的 `ProceduralGasVolume`：腔体、曲管、移动平面/径向遮挡、
遮罩 atlas、噪声与光学参数均来自项目作者数据；Renderer 不识别具体课件、机械节点名或阶段。
同一冻结样本提供 `VolumeDraw`、实际锚点与光照，随机性来自保存的 seed 与采样时刻。
生产绘制仅支持 `prepare_managed_with_budget`，兼容同步入口明确拒绝体积。

静态遮罩是线性 `Rgba8Unorm` 单级 atlas，体素 bounds 表示外边界。
每个切片 XY 使用 `clamp(uv * dimensions, 0.5, dimensions - 0.5)`，
Z 使用 `clamp(uvw.z * depth - 0.5, 0, depth - 1)` 后显式插值，禁止跨片过滤。
体积 shader 在有界投影矩形内积分解析密度，使用不透明/Mask 场景深度截短射线，
输出线性 HDR 预乘 RGB并保留宿主 alpha。有限模型不包含 CFD、体积多次散射或体积阴影。

含体积的宿主调用 `encode_with_linear_depth_overlay`（编辑视图使用对应 editor 入口），
取得独立深度快照后调用 `EffectRenderer::encode_with_depth`。体积 pass 只采样深度，
后续粒子 pass 才把快照用作只读附件，两者不在同一 pass 混用。
新深度桥在已准入样本上建立有预算的深度绑定；旧粒子 `encode` 保持零分配。
深度快照的复制、resize 重叠和提交保活由 Scene view 负责，Effect 资源仍由 prepared 租约保活。
没有新增独立 queue submit。Bloom、体积与透明物体的全局交织排序尚不支持。

## 体积无贡献计算回归

体积积分保留作者步数、原阈值、噪声/光学参数和采样位置，仅在原调用者不再消费结果时
跳过重复计算。零 intensity 仍保留吸收，远场 soot 与 flow-only 点火的 detail 依赖仍计算。
原始 WGSL 与真实 HDR 像素回归入口见
[零贡献参考夹具](../tests/fixtures/volume-zero-work-v1/README.md)。原生 GPU 矩阵不是全部
作者输入、视角或平台的普遍位等价；实际课件全尺寸存在极少量量化边界差异，定量范围、
完整冲程对照与当前实机门状态见
[内燃机性能记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/engine-runtime-performance-2026-10-21.md)。

## 预算和释放

默认同次准备最多 8 实例、16,384 粒子、32 表面，每实例另限 4,096 粒子、4 表面。
每实例最多 2 个体积、场景最多 8 个；单体积 16–128 ray steps，场景总步数上限 512。
体积 Uniform、深度绑定及线性 mask 使用相同设备/消费者与帧预算。
每实例使用纹理最多 32 个、64 MiB；纹理最长边 2,048，每个 renderer 最多 256 个，GPU 逻辑驻留 128 MiB；代理几何 8 MiB，单个静态代理最多
20,000 三角形；每个 PreparedEffects 的实例和相机 buffer 合计最多 4 MiB。
managed路径在创建GPU对象前统一预留本批完整静态资源及相机/实例数据；纹理按完整
mip链计费。正式帧路径还在创建冻结camera/instance buffer前准确预留其动态上传字节，
只剩本帧余额不足时返回None。静态源不得绕过scheduler即时全量上传。
物理数据在设备计一次，每个消费者计自己的工作集。旧 prepared 和提交帧
持有租约时不可驱逐。Queue 写入由独立上传提交保活，即使后续没有绘制也不能提前释放。
`clear_unused` 仅释放没有 prepared/提交租约的缓存；失败准备保留旧帧。

每个 prepared frame 持有自身不可变实例/相机 buffer，避免新的 prepare 覆盖在用旧帧；
每个 managed prepared 的相机/实例 buffer 同时计入设备和消费者预算，绘制提交必须
调用 `PreparedEffects::pin_frame`。驱动内部 staging 的实际开销仍不等于逻辑驻留计数。
旧`new(device)`/`prepare(queue,...)`不具备跨视图设备预算保证；`prepare_managed`虽有设备驻留预算，
仍是同步兼容入口，不受Host上传速率限制。正式应用使用`prepare_managed_with_budget`。
共享CPU打包许可、上传额度及完成通知见[分帧上传](frame-resource-uploads.md)。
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

R13当前证据见[分块FX验证](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/evidence/render-pipeline/r13-streamed-effects.md)：
Apple M4/Metal 8项实际GPU回归通过，同测试体wasm编译通过。它们不替代真实Cell项目播放、
浏览器运行或用户视觉验收，也不构成每帧性能承诺。
