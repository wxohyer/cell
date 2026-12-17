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
没有新增独立 queue submit。体积与透明物体的全局交织排序尚不支持。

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

## 浅水面

[SceneFluidRenderer](../src/fluid_scene.rs) 读取每个实例的 [FluidDraw](../../three_d/src/effects/fluid_system.rs) 和相位。求解目标为预热步数加上相位折算的完整 60 Hz 步数。每帧每个水槽最多追赶四步，时间倒退、跨周期、求解参数或局部风变化时从初值重放。只在呈现回执到达后接受候选状态。运行器双目用同一份候选数据，第二个回执不会重复推进。

[水面着色器](../src/fluid_scene/surface.wgsl)从水深重建法线，按视线角度混合菲涅耳反射和经水体吸收的背景色。优先使用场景环境贴图，无贴图时使用程序化天空。挡板先写入不透明深度。折射使用独立的 HDR 背景和深度快照，跳过越界或落在前景的采样。水面写入深度，供后续的烟火与粒子使用。此路径针对单层水面，多层透明体的递归折射不在支持范围内。

[显示分档](../src/fluid_scene/quality.rs)在校验原始定义后限制每个实例的求解分辨率和示踪数量，保留更小的作者值。触发限制时可从 `warning()`、工作台诊断和运行日志查看。Web 的平衡档和高档均限制为 128² 和 384 个示踪粒子。超出剩余上传额度时延后准备，不会用瞬时剩余预算反复改变模拟精度。

| 画质 | 桌面网格上限 | 示踪上限 | 液面采样 |
| --- | --- | --- | --- |
| 低 | 64² | 128 | 不读取背景快照，保留水色和反射 |
| 平衡 | 128² | 512 | 一次折射投影 |
| 高 | 256² | 1024 | 深度搜索和按粗糙度采样背景 mip |

每个实例每帧预留上传量为 `160 + 4 × 网格边长² + 12 × 示踪数量` 字节。平衡档只需一层颜色和深度快照，合计每像素 12 字节。高档增加颜色 mip 链，最多搜索 8 次。水面和玻璃共用目标时，玻璃在水面写入后重新捕获背景，平衡档水面只访问第 0 层。

[浅水公共场](../src/fluid_scene/fields.rs)由 `SceneFluidRenderer::field(instance, system)` 获取，持有最后一个已呈现步的只读快照。`column` 返回世界空间的水面高度、水深、浸没、法线与速度。在水面以上仍可查询水柱，`sample_world` 只在水体内部提供速度。跨步、回退和换源后应重新获取快照和身份，及时释放旧引用。专用示踪粒子读取第 n 步的水流，反馈开关决定第 n+1 步是否接收反向冲量。解析粒子的随机访问和烟雾密度保持独立。

[GPU 计时用例](../tests/fluid_performance.rs)逐帧等待提交完成，每档预热 60 帧，统计随后 600 帧的准备和总耗时、动态上传字节与消费者工作集峰值，并检查资源释放。运行 `cargo test --locked -p render --test fluid_performance -- --ignored --nocapture --test-threads=1`。总耗时包含 CPU、提交和 GPU 等待。复现步骤和实测数据见[浅水流程验收](fluid-validation.md)。

## 稀疏烟火

求解输入和运动边界见[烟火与场景刚体](fire-collisions.md)。

蓝图逐帧改变发射器的路径进度时，渲染器保留已有烟火场。每次呈现最多补算三个 60 Hz 固定步。
[路径进度采样](../src/fire_scene/runtime/path_progress.rs)在同一周期内按固定步的起点插值归一化弧长，再沿原曲线取位置和半径。
只保留已呈现的起点和一个尚未追上的目标。缺失的中间帧采用线性估计，无法还原逐帧发生的非线性变化。
跨周期时保留上一轮末值到边界，避免沿原路倒退。预热、发射开关和路径时间窗仍按各自的规则限制发射。
定位重播或清除进度覆写后，旧样本不再参与插值。

Scene、Prefab 和运行视图的 [SceneFireRenderer](../src/fire_scene/runtime.rs) 消费同一组冻结输入。各域独立求解。单域沿用原有射线或深度切片路径。多域按实例和系统身份稳定准入，使用[联合相机射线](../../fire/src/engine/shaders/volume-joint.wgsl)。从透视或正交近裁面出发，按各域稀疏盒出入口分段，相同深度同时处理，跳过真空与零长区间。每段按最细有效步长分配样本，累加局部光程加权的消光、散射与自发光，再统一积算透射率。仿射逆变换保留镜像、非均匀缩放与相机位于域内的情形。Depth32Float 裁掉不透明表面后方的光程，线性 Rgba16Float 只混合 RGB，保留目标 alpha。其后绘制解析特效，透明网格、玻璃和粒子不参加烟域联合积分。

[联合合成器](../../fire/src/library/scene_volume_renderer/joint.rs) 每域绑定原有场、烟和入射光三张纹理，四域加共享页表、光谱、深度及低分辨率结果共 16 个采样纹理槽。逐帧在 GPU 复制有效页表行，最多 512 个稀疏盒、64 MiB 页表。混档取最细分辨率。低分辨率中间图最多 32 MiB，超额直接全分辨率积分。清屏深度使用过滤后结果，有不透明深度的像素按原始深度重新积分。回归使用固定种子 202602、第 6 步，在真实稀疏场上反转槽位，分别打印重叠区及边缘的半精度误差。

```sh
cargo test --locked -p cell_fire --lib joint_pages
cargo test --locked -p render --lib fire_joint_camera -- --include-ignored --nocapture --test-threads=1
```

启用「照亮场景」时，几何绘制前先按发射器归约同一模拟步的发光体素。归约使用体积着色的温度光谱、烟尘、颜色和亮度。
[灯光打包](../src/fire_scene/lighting.wgsl) 在 GPU 上把亮度加权中心变换到相机相对坐标，将线性 RGB 积分转换为点光的颜色和强度。实例颜色、透明度、强度及「照明强度」同时影响结果。缩放以等体积尺度的平方调整光强。

每个系统保留最亮的四个发射器，亮度相同时按发射器顺序选择。点光只占相机 uniform 剩余槽位，优先保留全部已有灯光，再为每个系统保留一盏主灯。每帧覆盖上帧结果，零发光量、关闭系统或重播时没有残光。归约、灯光复制、几何和体积在同一编码器中完成，无 CPU 回读。
场景灯和工作室灯模式都接收烟火光，关闭照明、无光照和纯色视图不接收。

求解器需要 SHADER_F16、TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES、每阶段至少 8 个存储缓冲区和 4 个存储纹理。
编码期间只追加合成命令，成功呈现后才提交求解步。设备和运行身份改变时随视图重建。

### 烟火点光阴影

Scene、Prefab 和运行预演共用显示请求的阴影开关。打开「照亮场景」并启用视图阴影后，
GPU 按当前发光中心生成六面投影矩阵。`PointShadowDepth` 在主着色前逐面清空、绘制
Depth32Float 数组，各面复用[方向光阴影](directional-shadows.md)的相机缓冲和投影管线。
相机矩阵的复制与各面绘制交错编码，不回读 GPU。没有方向光时仍能产生火焰阴影。

每个视图最多给四个已进入相机的火焰点光分配阴影。先轮流选择各系统最亮的发射器，
有余量再按各自的亮度次序分配。其他光源仍可照亮模型。低、标准、高档每面分别为
128、192、256 像素，深度数组上限为 6 MiB，还受单图上限、设备层数、设备与视图所属消费者预算约束。
分配失败时优先保留主方向光或环境遮蔽，基础照明不依赖阴影分配。地图跟随视图保活和退役。
`StaticViewStats` 的 `point_shadow_lights` 和 `point_shadow_resolution` 报告已分配的灯数和单面尺寸。
`shadow_bytes` 与 `shadow_draw_calls` 包含所有阴影通道。零能量的灯槽不贡献明暗变化。

投影遵守模型的 `cast_shadows`，接收遵守 `receive_shadows`。支持骨骼、实例变换、镜像、
剖切和 Mask 裁剪。Blend 只接收，独立透射通道不投射也不接收。接收端按最大轴选面，
使用重叠边界、随距离变化的偏移和 3×3 PCF。遮挡仅衰减对应点光的直接贡献，保留其他灯光、
环境光和自发光。手动添加的普通点光源保持原有行为。

### 烟雾体积阴影

开启视图阴影后，`SmokeDensity` 在场景着色之前将各系统当前步的平滑烟密度从稀疏页表
[重采样](../../fire/src/engine/shaders/smoke-shadow.wgsl)到独立的三维区域。关闭「照亮场景」的系统仍可遮挡其他系统的火光。
「烟雾 → 阴影密度」控制该系统的消光系数，设为零即可关闭它对表面的烟影。调整该参数不重启模拟。

[接收着色器](../src/three_d/shadow_sample.wgsl)将每盏入选火光到表面的有限线段变换到各自的烟域，
裁剪到局部边界，按局部路程做至多 24 次中点采样。光学厚度是烟密度、阴影密度、实例透明度和步长乘积的累加。
各烟域厚度相加后取负指数，与实体可见度相乘，只影响对应火光。接收点后方的烟雾不会投到该表面。
此贴图用于接收阴影的场景模型与地面网格。烟雾内部的自阴影直接采样求解器的稀疏场，跨域遮挡使用独立的散射纹理，编辑器辅助网格不受光。

每个视图最多四个烟域，每域 64³ 个 R16Float 纹素，占 512 KiB。三维贴图按 Z 分段，
按烟域边界限制过滤。非常分散的发射器共用一个系统的包围盒，细烟细节受采样分辨率限制。
阴影预算先保留已有几何阴影。没有实体投影物时跳过六面绘制，`point_shadow_resolution` 为零，
`point_shadow_lights` 仍报告受烟影影响的火光数量，`smoke_shadow_volumes` 报告实际使用的烟域数量。

### 体积光与烟雾自阴影

场景使用实际进入相机的火光。每个视图按点光阴影相同的轮选顺序取至多四盏灯，
[传入各烟雾系统](../src/three_d/lighting_scattering.rs)。关闭「照亮场景」的系统仍能受光。
几何接收者、表面烟影贴图和透视相机都不是体积受光的前提。场景取亮度最高的方向光，
没有方向光时保留环境底色。独立特效预览仍使用原有的预览光。

几何绘制前准备平滑烟密度并归约发光量。相机确定灯位后，GPU 把相机相对位置、范围、
线性颜色和强度复制到各系统。体积合成前在已有的稀疏光照网格上做[单次散射](../../fire/src/engine/shaders/scattering.wgsl)。
点光使用带有限半径的平方反比衰减，散射角在世界空间求取。透视相机取眼点到采样点的方向，
正交相机取平行视线。只要本系统分到灯位，就以入选点光替代整个系统的六向局部辉光估计，避免重复照亮烟雾。
超出灯位上限的发射器仍可直接发光，不单独计算其体积散射。
半分辨率切片和全分辨率积分共用入射光，保留相机到烟雾的消光和不透明深度裁剪。

「烟雾 → 散射」控制 Henyey–Greenstein 相函数，零为各向同性，正值偏向前向散射。
「阴影密度」控制光源到烟雾采样点之间的消光。关闭视图阴影或设为零仍保留散射。
每条入射线在当前连续烟域内最多采样 24 次，按求解器局部距离累加光学厚度。
自阴影只计算当前系统的当前稀疏包围盒，其他系统由共享烟域补充。烟雾本身可作为几何阴影接收者。体积在深度图写完后按相机灯索引读取实际分配的六面图及有效主光图，采用 3×3 比较过滤。直射和多阶注入分别乘一次烟雾透射和几何可见度，无图时仅跳过几何遮挡。
有视图光照的烟域每次呈现都重新计算入射光，暂停时移动相机也不会复用其他视角的散射结果。

### 跨烟域遮挡与多次散射

[SceneFireRenderer](../src/fire_scene/runtime.rs) 为存在受光烟雾的视图准备一套
[SmokeTransport](../../fire/src/engine/scattering/transport.rs)。它与表面烟影共用同一模拟步的平滑密度，
独立选择参与体积光的烟域。没有模型或只有方向光时也能工作。烟雾可见密度为零的系统仍可凭
「阴影密度」遮挡直射光。关闭视图阴影时保留散射，直射光不再因沿途烟雾衰减。

[直射光](../../fire/src/engine/shaders/transport-common.wgsl)逐域求交，点光止于发光中心，方向光射至各域远端。
每域沿局部光程最多采样 24 次，以该域的阴影密度和实例透明度累计光学厚度。接收域沿用原有稀疏自阴影，
按本帧烟域编号跳过自己的副本。编号与点光顺序、表面烟影槽及最终透明层绘制顺序相互独立。

[多次散射](../../fire/src/engine/shaders/transport.wgsl)先以同帧入选灯光求一次散射的方向平均值，
再用六个轴向和八个对角方向加权积分两轮，得到二阶和三阶入射光。每条射线在烟域出入口分段，
跳过真空，在重叠区合并各域的消光和散射源。每段最多 12 步。间接路径使用烟雾可见密度、
线性颜色和实例着色，反照率限制在 0 到 1。最终仅将二、三阶间接光加到原有视角相关的一阶光上。
多阶计算采用各向同性近似，不包含四阶及更高阶或表面反弹，也不改变透明层的相机合成顺序。

每个视图至多四个烟域，每域 32³。共享一张 R16Float 密度纹理和两张轮换读写的 RGBA16Float 光照纹理，
共 2.25 MiB，独立于表面阴影图。极细的烟丝、大范围分散的发射器和窄角度入射光受空间及角度采样精度限制。
每帧完整覆盖活跃区域，无跨帧累积或 CPU 回读。无受光烟雾时跳过多次散射。

运行 [GPU 回读回归](../../player/src/scene/execution_view_tests.rs)验证遮挡层数、遮挡域颜色、光路外烟域、
系统顺序、仅方向光、暂停重绘和全／半分辨率结果。

```sh
cargo test --locked -p cell_player --features scene --lib fire_scattering_ -- --include-ignored --nocapture --test-threads=1
```

### 普通灯照亮烟雾

体积取相机接纳的点光与聚光灯，按线性亮度乘光强降序、相同亮度按相机槽位稳定取前四盏。
火光另有四盏入射预算，主方向光不占以上槽位。点光和聚光使用表面同一套逆平方、有限范围与锥角余弦衰减。
几何阴影共用至多四组六面图，至少容纳两组时优先为一盏普通灯保留一组。剩余空位再给普通灯。
无几何贴图仍计算各灯的烟雾透射。无直射光时不补默认太阳。相机统计中的
`volume_scene_lights`、`volume_scene_lights_dropped` 和 `volume_scene_shadow_lights` 分别记录普通入选、溢出和有几何图的灯数。

固定步速度查询和粒子位移投影见[烟火速度场与粒子随流](particle-advection.md)。

### 热折射、烟雾细节和辉光

Scene、Prefab 与运行视图以本视图的 `FireOptics` 参数控制热折射和烟雾细节。两者默认强度分别为 0.65 与 0.12，设为 0 可分别关闭。使用 `ScenePreview::set_fire_optics` 或 `SceneExecutionView::set_fire_optics(controls, bloom)` 进行运行时对照。Scene 与 Prefab 把辉光开关写入原有 `DisplayRequest.bloom`，Player 默认关闭。控件不写入作品，修改时保留求解步与有效场。

* 热折射使用当前稀疏场里的归一化热量。每域沿相机射线在不透明深度之前积分，最多 32 个完整步加每个相交盒的余段。各域叠加到本帧清零的 R16Float 热图。热梯度驱动对冻结 HDR 快照的位移，幅度小于 3 像素。边界、较近的不透明像素和跨深度采样会保留原色。选择框、Gizmo、窗口 UI 均在其后绘制。此近似仅处理求解器当前可见砖块目录，未处理透明材质间的多层折射。
* 细节在 [烟雾滤波](../../fire/src/engine/shaders/lighting.wgsl) 中重建，读取同一步速度池，以局部烟格坐标和交错速度的三个分量做短时平流。每 30 个固定步交叉淡化两个相位，位移上限 6 格。仅调制原有非零密度，偏差不超过 25%。全、半分辨率、联合积分和烟影共用渲染副本，不写回速度、密度或热量。
* 辉光在烟火与粒子合成之后提取 HDR 高亮，按 2×2 降采样，以归一化帐篷核上采样并加回 RGB。默认阈值 1、软过渡半宽 0.5、增益 0.12，可用 `FireOptics` 独立调节。内容矩形以外不采样或写光，保留目标 alpha 和原有曝光。亮度比较发生在显示映射前。
* 主图、阴影和 AA 优先。热折射按每像素 10 字节加 4 组 80 字节常量预算，辉光按半尺寸向上取整的 8 字节纹素加 32 字节常量预算。查看 `StaticViewStats` 的 `heat_bytes`、`bloom_bytes`、`heat_budget_limited` 和 `bloom_budget_limited`。能力不支持时，计划保留原有 `BloomUnavailable` 原因。数字不含驱动管线和求解器本体。

原生自动化对照采用种子 37、6 个 1/60 秒固定步、64×64 线性棋盘、左半屏不透明遮挡和亮度 16 的高光。设置 `CELL_LIGHT_QA` 为已存在的目录，可保留原始 RGBA16Float 及固定映射 PNG。运行 `cargo test --locked -p render --lib fire_optics -- --include-ignored --nocapture --test-threads=1`。逐项比较 base、heat、detail、bloom、all，暂停重绘应与 all 相同，复位应回到 base，清场应仅剩棋盘。另一个自动用例通过 StaticSceneRenderer 入口切换 35×55 与 61×85，曝光增益 0.4 与 1，在 0.0001 暗底、半亮背景、方形内容黑边和仅够主图的预算下检验输出。仍需在本机观察快速运动时的轮廓。
