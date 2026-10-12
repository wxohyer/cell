# Raytrace · 独立路径追踪实验

独立workspace与主workspace使用同一锁定wgpu版本和`../../vendor/wgpu`窄补丁，
保证Native/wasm共享API一致。构建使用`--locked`；来源边界见
[当前RT0–RT9总清单](../../docs/development/path-tracing-current-status.md)。

Rust + wgpu Compute / WGSL，界面使用 EUI / eui_components。本目录为独立 Cargo workspace，
通过 `render/pathtrace` 使用正式可选核心；来源读取、样例、界面与作业 Host 留在实验中。
所有控制项仍是临时预览状态，源资产只读。

Native 目录发现与下载环境缓存检查在独立后台执行，取消／失败保留当前目录；窗口可先使用
内置场景。可选 OIDN 探测在首个已发布预览后启动，避免 SDK 动态库加载阻塞 AppKit 初始化。
默认先显示原始 64SPP，可用能力只启用派生降噪，迟到结果尊重用户操作；Raw 与目标 SPP 不变。
实际启动、三模式视口及 GUI→CLI 配方回放证据见
[Native 补验收](../../docs/development/evidence/pathtrace-native-startup-2026-10-06/README.md)。

可选 Native 导航诊断：启动前设置`RAYTRACE_NAVIGATION_REPORT`为新的绝对JSON路径，关闭应用时
冻结并原子导出会话。默认关闭；不改变250ms导航窗口、质量或调度。最多保留256个请求，
分别统计有效Orbit／Pan／Zoom的完整帧发布观察、真实外部图像注册及对应UI命令完成回调。
报告包含被取代、取消、abandoned、pending、容量丢弃和阶段缺失率；条件成功pXX不能代替
全部输入或屏幕显示时延。所有权／CPU与实际Metal／窗口证据见
[RT4k导航诊断](../../docs/development/evidence/pathtrace-rt4k-2026-10-07/README.md)。
四／八槽固定语义轨迹重复、真实窗口及跨250ms退役两分支回归见
[RT4l导航回归](../../docs/development/evidence/pathtrace-rt4l-2026-10-07/README.md)。
显式回拨Host导航时钟仅验证机制；当前自然轨迹预览均到达，默认策略保持。

Core已提供共享CPU候选和GPU三段增量refit，Host预算及实际Metal回归见
[RT4n证据](../../docs/development/evidence/pathtrace-rt4n-2026-10-07/README.md)。
对象页“预览姿态”提供有界数字实例选择与本地 TRS Draft；应用后异步更新光追，取消保留已确认姿态。
非基底仅开放光追；恢复完整帧后开放光栅／分屏。源资产与作者状态保持只读。
预算、Native 输入与 GUI→CLI 逐字节回放见[RT4q证据](../../docs/development/evidence/pathtrace-rt4q-pose-controls/README.md)。
CLI `--instance-pose FILE`可应用最多256项source-order绝对f64矩阵，独立pose配方严格保存
基础／有效输入摘要与位模式；现有static配方不变，`--recipe`不允许外部pose覆盖。
实际出图／线性数据回放与预算见[RT4p姿态配方](../../docs/development/evidence/pathtrace-rt4p-pose/README.md)。

Native headless诊断可用`--comparison-seconds`，要求raw capture与performance report、冻结Denoise Off。
按真实采样墙钟窗口在下一完整sweep暂停并排空，保存实际SPP；原target不改、暂停不冒称complete。
默认路径和原timeout失败语义保持。范围与实际Metal对照见
[RT0同采样窗口捕获](../../docs/development/evidence/pathtrace-rt0-time-window-2026-10-12/README.md)。

输出页可选“独立随机”与“低差异 · Sobol”；档案改变重置采样，增加目标SPP继续同一前缀。
CLI用`--sampling counter-hash-v1|sobol4-shuffled-scrambled-v1`，严格配方保存明确版本且不允许覆盖。
默认保留独立随机，低SPP与不同场景收益／退化见
[采样证据](../../docs/development/evidence/pathtrace-rt3g-2026-10-06/README.md)。

输出页“输出曲线”可选高光压缩与线性检查，CLI用`--display-profile`选择对应版本。
显示变化复用Raw／已降噪前景，不重新采样。严格配方必须包含该字段；旧配方或未知档案明确拒绝。
NPY捕获包含`<u4`实际样本图、冻结配方、逐文件SHA及最后发布的metadata；显示曲线／EV不应用到NPY。
未完成目录不表示有效捕获，诊断图明确标为非辐射数据。详见
[显示与对照证据](../../docs/development/evidence/pathtrace-rt3h-2026-10-06/README.md)。

输出页“光追法线高光滤波”提供原有／实验两档，默认原有；CLI为`--normal-filter`。
实验只覆盖合格生成mip的primary缩小采样，界面显示潜在绑定数量，其它回退。
它改变有效积分粗糙度，切换重置Raw；作者材质粗糙度不改。量化、数据资格与明显退化见
[法线滤波证据](../../docs/development/evidence/pathtrace-rt3i-2026-10-06/README.md)，不能把开启视作普遍改善。

输出页“光追遮罩过滤”与 CLI `--mask-filter` 提供默认 `mip-threshold-v1` 和可选
`primary-base-material-v1`。后者对 primary Mask 的所有材质贴图读取当前 base 级并超采样，
保留材质与孔洞关联，可能增加颗粒；不能恢复来源缩图信息。严格配方必须记录此字段。
恒定不透明顶点 alpha 在 cutoff=1 的孔洞已修复；范围与实际覆盖验证见
[Mask 证据](../../docs/development/evidence/pathtrace-rt3j-2026-10-06/README.md)。

- [设计](design.md) · [上游源码参考](source-analysis.md)
- [工作台交互原型](../../design/products/raytrace-workbench/README.md) · [升级实施计划](../../docs/development/path-tracing-implementation-plan-2026-10-05.md)
- [GLB 预览转换器](tools/gltf-prep/README.md) · [OIDN 与许可证说明](tools/oidn-notice.md)

## 运行

从 Cell 根目录运行，使用 Cargo manifest 与锁文件指定的 Rust / wgpu 版本：

```bash
python3 scripts/check_environment.py

# 压缩 GLB / WebP / 缺切线等来源的预览转换需要 Node.js 22+
npm ci --prefix arena/raytrace/tools/gltf-prep --no-audit --no-fund

# 可选：下载并校验官方 OIDN 2.5.1 Apple Silicon 包，只放到本实验 target/
arena/raytrace/scripts/setup-denoise.sh

cargo run --locked --manifest-path arena/raytrace/Cargo.toml --bin raytrace

# macOS 本地应用包：arena/raytrace/target/Raytrace.app
arena/raytrace/scripts/bundle-macos.sh
```

默认只读资源目录为 `/Volumes/App/Github/3d-demo-data`；可用 `RAYTRACE_ASSETS_OVERRIDE`
指定另一目录。默认优先打开 NASA Perseverance Rover，使用 Aristea HDR、柔光箱和白色背景。
该目录不可用时仍可使用内置场景和文件选择器。实验 lockfile 独立维护，与主工作区保持同一 wgpu 版本。

OIDN 优先查找 `RAYTRACE_OIDN_LIBRARY` 指定路径和本实验的官方缓存，也可只读复用已安装
Blender 的 OIDN。没有可用库时默认关闭降噪，原始路径追踪仍能运行；安装后重启应用。
文件转换的 Node 可由 `RAYTRACE_NODE` 指定，另兼容 macOS 常见安装路径。

## 控制面板

| 分组 | 实际功能 |
| --- | --- |
| Model | 本地 GLB 搜索选择、文件打开、Cornell Box、材质球 |
| Path Tracer | 16/64/256/1024 SPP、256/512/768/1024 输出、反弹上限、像素批次预算、降噪、法线/深度诊断 |
| Camera | 相机视场角、适应模型；视口旋转、平移、缩放 |
| Backdrop | HDR 搜索选择与文件打开；无舞台/地面/展台；环境/白/灰/黑/透明背景；模型灯光/无解析灯/摄影棚/柔光箱；环境强度、旋转、曝光 |
| Material | 材质球金属度与粗糙度，只更新对应材质参数 |

模型和环境输入框支持键入名称筛选、方向键和 Enter 选择，长列表分页滚动显示。
透明背景导出带Alpha的PNG；其他背景输出不透明PNG。背景颜色只影响相机可见背景，不替换照明环境；“无解析灯”仍保留 HDR 与模型自发光。

### 交互与渐进显示

- 拖动/连续调参时使用 128px、最多3次反弹的完整预览；停下250ms后恢复指定质量。
- 改相机和采样尺寸复用已上传场景与管线。金属度/粗糙度每个材质仅更新16字节，不重建BVH。
- 只发布完整图像：工作累积与前后展示缓冲分离，GPU确认完成后换图。新视角准备期间保留上一完整画面。
- 低清转正式分辨率时先积累4 SPP再替换旧预览（目标低于4时遵守目标）。
- OIDN在结束采样/暂停后的快照上异步运行，复用CPU worker；拖动期间不逐帧降噪。过期结果不会覆盖新视角。
- 曝光变化只重做显示，不清空样本。取消不会因自动恢复分辨率而自行重启。

SPP是每像素样本数，不是FPS。进度在完整GPU采样轮完成后更新；完整读回用于初始诊断、
定期检查、最终输出和显式导出，避免每8 SPP传回整张图。PNG导出当前快照，低清预览/取消后的
快照可能小于设定的最终分辨率，以状态栏的实际采样尺寸为准。

状态栏“采样秒数”累计原始作业的活动墙钟：完成、暂停、取消、失败和来源加载等待时冻结，
恢复或提高目标SPP继续累计，重置／新来源清零。完成后的导出、降噪发布和显示变化不增加
采样耗时；该值包含Host观察回执的等待，不能当GPU timestamp。Native控件／分屏／严格回放、
计时修复和九姿态残差证据见
[RT3m](../../docs/development/evidence/pathtrace-rt3m-2026-10-07/README.md)。

## 无窗口出图

GUI和CLI使用同一个 `RenderJob` 与积分核心，CLI不创建隐藏窗口、不分配大展示缓冲：

```bash
cargo run --locked --manifest-path arena/raytrace/Cargo.toml --bin headless -- \
  --scene cornell --size 512 --spp 64 --out arena/raytrace/captures/cornell.png

cargo run --locked --manifest-path arena/raytrace/Cargo.toml --bin headless -- \
  --glb /Volumes/App/Github/3d-demo-data/models/nasa-m2020/Perseverance.glb \
  --hdr /Volumes/App/Github/3d-demo-data/hdri/aristea_wreck_puresky_1k.hdr \
  --lighting light-box --background white --stage none \
  --size 768 --spp 16 --denoise true --out arena/raytrace/captures/rover.png
```

`--help` 列出 seed、tile、超时、曝光、诊断等参数。CLI默认`--buffer-abi compact4`；`extended8`要求实际8槽，不足明确拒绝。严格配方冻结ABI，不允许flag覆盖。
CLI默认不降噪；`--denoise true`显式请求OIDN。
`--denoise-prefilter true`额外预滤波辅助图，要求开启降噪；GUI的“预滤波辅助图”默认关闭。
`--capture-npy`导出降噪前HDR，`--capture-filtered-npy`导出实际降噪后HDR；两者guides仍为原始样本均值。
输出PNG为显示映射后的sRGB，`TraceImage.pixels`保留线性HDR及独立coverage。

`--performance-report /Volumes/App/codex/Cell-raytrace/report.json` 可选输出有界 Host 墙钟分段，
记录实际配方、shader摘要、设备与结果，拒绝覆盖已有文件。它可随严格配方回放使用；
加载总段包含导入／准备，采样段包含 Host pump 与最终读回。
`cpu_preparation` 另记录正式 Core 的成功阶段：材质／纹理、逐源 mesh BLAS、TLAS、灯光提案、
能量表与最终打包。`Preparation` 包含全部阶段，`GeometryPacking` 包含 BLAS／TLAS，父子不可重复相加。
事件仅同步短借用，默认无计量；固定 owner 按实际 inline 大小准入，排除现有账本／allocator bookkeeping。
成功报告要求完整阶段各一次、每个源 mesh 恰好一次 BLAS 且序号连续；失败／取消不补成功 End。
这只能作为 CPU builder Host 墙钟观测，不能当 GPU timestamp、屏幕首图或完整内存证明。
本版[开关与历史输出对照](../../docs/development/evidence/pathtrace-rt0-cpu-stages-2026-10-12/README.md)。
新报告不改变 Raw／PNG／配方结果；口径、33 次真实重复及限制见
[RT4a 基线](../../docs/development/evidence/pathtrace-rt4a-2026-10-07/README.md)。

M43报告增加`batch_policy`和`host_batches`：请求tile受Background quantum131072与剩余像素
限制，实际采样tile从Core编码回执捕获。仅在请求报告时启用固定Host计量owner（原M43本机21,520B，V03b增加固定work计量后由当前sizeof决定，
按实际sizeof准入），
区分采样与其它批次，统计编码／提交调用／提交至Queue回调／回调至Host观察／提交至观察。
p50／p95／p99为固定直方图的分位上界，含CPU、队列和poll派发等待，不是GPU执行时间或GUI
输入p95。诊断未排清、计数失配或实际像素工作量不符时拒绝发布成功报告。

V03b 的 `host_batches.work` 从实际 Core 编码点记录 scene上传字节、sample、publication copy、真实ticket；
上传ready沿原receipt退役，readback直到原Core接受CPU图／serial增加，首图不代表屏幕或target。
固定WorkState共用原diagnostics owner／callback，默认关闭，无额外poll／snapshot／readback。
Queue回调不作map-ready；未分类refit／patch／denoise路径只标记进入，不冒称实际工作。
重叠区间不相加，来源/峰值/动态与原矩阵仍开放，见[本版原门](../../docs/development/evidence/pathtrace-rt0-encoded-work-2026-10-12/README.md)。

V03c `source_stages`记录19个真实来源阶段，父子跨度不能相加，warm的Node保持NotRun/null，
Raster独立不可用保持明确outcome。`managed_gpu_budget`来自原DeviceBudget mutation高水位，
不是Host抽样最大值或driverVRAM；CPU原managed peak也不等于完整512MiB／RSS。
Native `RAYTRACE_ASSET_CACHE_DIR`可选绝对<=512B派生cache位置，默认原target/asset-cache，
不进入receipt/key/profile；使用专用空QA目录实际cold转换，无需移动共享cache。
原cold/warm身份／payload门和范围见[本版证据](../../docs/development/evidence/pathtrace-rt0-source-peaks-2026-10-12/README.md)。

## 核心能力与资源适配

导入同时保留不可变规范资源、Model owner、一次生成的 ModelProjection 和已验证的
primitive／完整 mip 缓存，供正式光栅接入；Trace 适配核对指纹并复用这些解码结果。
Existing 重组复用同一 canonical Arc，来源 GLB 与舞台／环境仍分开。Native 已接入
光栅／光追／同镜头分屏，来源光栅准备失败时显示原因并保留光追。canonical payload 默认最多384 MiB（blocks＋verified allocations），
另有128 MiB解码上限；payload统计独立于下文Host账本，不能作为整个作业峰值。
Host已分别登记规范输出、原始TraceScene深副本、来源元数据与冻结输入的实际所有者。

- 静态三角形、共享网格BLAS/实例TLAS、有界16-bin SAH／可取消median回退、近先遍历和阴影any-hit。
- GGX VNDF、互易多散射补偿和能量耦合漫反射；光滑镜面使用独立delta。Metallic-Roughness、IOR／Specular、六类PBR贴图、UV0–3/变换/wrap、完整mip与primary最近／双线性／trilinear过滤；secondary仍LOD0。
- Opaque、Mask及随机Alpha Blend覆盖；Blend不是玻璃折射。
- 点光、方向光、聚光、矩形光、自发光网格、HDR；NEE/MIS与Russian roulette。全黑HDR不占有效灯光采样概率。
- 解析灯对相机不可见，反射/间接路径与阴影仍考虑灯；作者自发光网格仍可见。
- 默认4个storage buffer，可显式请求同算法8槽；无硬件ray-query、bindless或浮点原子前提。
- OIDN辅助albedo/normal来自实际primary样本的float累积；含receiver的Pixel为80字节，分配按实际stride；无效样本计数为每像素8位饱和计数。

来源转换在独立Node进程执行：解压Draco/meshopt，解码量化属性，WebP转PNG，为法线贴图生成
MikkTSpace切线，并按预览预算缩小纹理。GUI纹理质量与CLI `--texture-edge` 共用512／1024／2048／0四档，默认512；0保留尺寸但仍受预算限制；不会修改材质Alpha模式来规避不支持项。
原始资源只读，内容校验缓存仅在 `target/asset-cache/`，不随仓库分发；遵守源目录各模型的许可。

该资源目录包含78个GLB、21个外部glTF和68个HDR。菜单只显示通过静态格式预检的GLB/HDR；
选择时仍做完整解析、预算与几何校验。NASA Rover原始199307个三角形中的62个严格零面积面被
过滤并记录诊断，其余199245个面保留；有限小面不按固定面积阈值删除。

## 模块边界

| 文件 | 职责 |
| --- | --- |
| [正式 input](../../render/src/pathtrace/input.rs)、[adapters.rs](src/adapters.rs) | 冻结CPU输入、规范Cell资源与已有导入器适配 |
| [catalog.rs](src/catalog.rs)、[asset_prep.rs](src/asset_prep.rs)、[loader.rs](src/loader.rs) | 只读目录、缓存转换、可取消CPU加载 |
| [cpu_budget.rs](src/cpu_budget.rs)、[cpu_scene.rs](src/cpu_scene.rs)、[cpu_prepare.rs](src/cpu_prepare.rs)、[cpu_resources.rs](src/cpu_resources.rs)、[cpu_image.rs](src/cpu_image.rs) | Host规范资源／派生输入／准备结果／图像的分配前准入与所有权记账 |
| [stage.rs](src/stage.rs)、[正式 prepare](../../render/src/pathtrace/prepare.rs) | 临时舞台/灯组、有界BVH与GPU数据准备 |
| [正式 tracer](../../render/src/pathtrace/tracer.rs)、[job.rs](src/job.rs) | 设备资源、采样、完整帧发布、预算、回读、取消 |
| [denoise.rs](src/denoise.rs)、[app.rs](src/app.rs) | Native降噪worker、EUI组合与临时参数 |

GPU资源使用 `DeviceResources`、consumer lease和FramePins记账；提交完成前保留租约。
每作业上传有界，尚未做所有UI/后台生产者的统一帧配额仲裁。CPU准备、图像转换与编码在worker上执行。

GUI与headless加载共用进程内2GiB CPU账本：派生场景先按最终顶层容量预留，
更换／关闭环境时跳过原HDR复制；准备结果保留typed与packed两份，按实际Arc所有者
释放。取消／失败只退本次临时额度，旧结果仍占用。HDR文件冻结后若增长则拒绝，
避免Vec隐式扩容。见[本段验证](../../docs/development/evidence/pathtrace-rt2c-2026-10-05/loading-results.json)。

这是已接线阶段的managed layout限额，尚未覆盖原始场景／规范资源／来源元数据、
图像回读／降噪／导出／上传副本。解码库工作集、allocator、stack、GPU与进程RSS
也不在该计数中；整体Host峰值准入继续实施。

File/Dialog来源预处理增加144MiB阶段额度，覆盖原始／转换GLB的两份64MiB缓冲与
有界诊断、Host路径metadata。冻结GLB的Arc<Vec>移动原buffer，bytes与容器分别登记，
单独保留bytes的consumer也继续收费。源日志最多4096行、每行4096字节，追加一条摘要；
错误只转换有界尾部，不复制完整lossy日志。[来源证据](../../docs/development/evidence/pathtrace-rt2c-2026-10-05/frozen-results.json)。

无窗口 QA 可加 `--capture-npy DIR`，输出降噪前的线性 RGBA 与 albedo/normal 引导。
这是标准 NumPy NPY 交换数据，用于固定 seed 的逐元素对照，不是 Cell 作者资源或项目协议。

## 验证与限制

2026-10-04，Apple M4 / Metal：

- Native构建/全目标检查、wasm32核心编译、局部文档与格式检查通过。
- 实际运行了参考Rover网页的拖动、缩放、环境/灯组切换及降噪开关，确认其完整低清预览和后处理流程。
- 本地Rover、Ingenuity实际导入与渲染；窗口检查了模型搜索选择、舞台、背景和布光切换、相机拖动。
- 一次同机端到端对照：旧版Cornell 512²/64 SPP约13.1秒，新版约10.5秒；只作本次运行证据，非稳定性能保证。
- Rover 768²/16 SPP加guided OIDN的离屏运行约5.1秒（含CPU准备、GPU、读回及降噪）。多窗口并发会影响时间。
- 未新增或运行Rust测试套件。全库文档检查仍有其它既有验收文档的缺失日志链接。

明确限制：Native/Metal优先；wasm仅核心编译，未接入浏览器宿主。外部glTF/动画/蒙皮、玻璃与
复杂材质扩展、烘焙、正式Project预览服务、wavefront优化尚未接入。当前目录选择器会排除已知不支持格式。
primary已接入mip／footprint，secondary／shadow／emitter仍LOD0；预览缩图会损失纹理细节。OIDN原始guides与beauty共用实际抖动样本；透明worker采用相同coverage条件化，
默认使用 `cleanAux=false`；可选辅助预滤波成功后才使用 `cleanAux=true`，复杂细边/透明覆盖仍需更多对照。

预算仍明确生效：GLB64MiB、20万输入三角形、65536实例、4096材质、累计8388608 texture/HDR texel、
单HDR4194304像素、256解析灯；GPU还受实际设备绑定与共享驻留限额约束。
生成物与运行日志位于忽略目录 `captures/oct04/`；缓存/下载库/Node依赖均未纳入源码资产。

### RT2b 源场景、相机与 OpenEXR

对象页可选择同一冻结 GLB 的源场景与相机；场景选择复用正式导入器，未给默认场景时
保留候选供选择。相机保留 perspective/orthographic、aspect 与裁剪；正交视域可缩放，
FOV 禁用。剪切／反射／退化／不可表示范围有不可激活原因。取消和失败不会丢失已应用来源。

环境搜索与文件对话框支持 HDR/EXR。EXR 仅接单层全分辨率线性 Rec.709 RGB(A)、
half/float、单 mip；DWA/HTJ2K、deep/multipart 与隐式 crop 明确拒绝，头部和块预算先于解码。

```bash
python3 scripts/fetch-environments.py
cargo run --locked --bin headless -- --glb model.glb --source-scene 0 --camera 1 --hdr environment.exr --size 512 --spp 64 --out captures/source-camera.png
```

下载脚本在 ignored target 中取得官方 1K Studio Small 09 的 HDR/EXR；摘要匹配后自动加入
菜单，原素材目录只读。CLI camera 值为冻结准备 GLB 的源节点 index；size 为最长边，
源 aspect 决定实际输出宽高。完整作业快照已在下方 RT2d 接入。

[RT2b 验收与数值边界](../../docs/development/evidence/pathtrace-rt2b-2026-10-05/README.md)
记录实际 EXR、源相机、Native 最小化新作业与 CPU/GPU 回归；RT3 的画质验收尚未完成。

### RT2c CPU账本基础

`cpu_budget`提供checked准入、失败自动退款和常驻租约。已登记的不可变Arc由唯一共享
账本保留一个keeper；原子try_unwrap证明没有其它强拥有者后，在锁外完成析构才退款。
固定点回收处理父容器释放的子Arc，未消费消息／旧作业／renderer持有的别名继续收费。
不能用Weak强计数0作为析构完成证明。同一Arc不得登记到不同账本，登记对象不能强持有
账本形成环，也不能再make_mut或移动／扩容。非共享CpuOwned先析构值再退款，析构panic
保留收费并停止新准入。可变worker增长后先装入新lease再释放旧lease；增长失败先销毁worker。

`cpu_scene`按实际capacity报告Tracing输入布局，并在复制前计算精确请求容量。
复制包含所有几何属性、纹理、名字、诊断和HDR，逐chunk可取消；替换环境时可跳过
原HDR复制。生产loader已接入派生场景／HDR输出／PreparedScene与冻结来源的准入。
规范块复制、正式Model／Material／Texture描述副本、投影输出、完整proof／decoded／mip
也在分配前预留，并分别跟踪共享子件。原始TraceScene与SourceViewMetadata以不可变Arc
直接返回；诊断在冻结前精确复制。内置工厂也按固定几何／环境容量提前准入。
BTree节点采用锁定Rust实现的保守布局上界，
String／Vec采用实际capacity；它不把共享child payload重复计入父容器。

尚未覆盖导入器typed JSON／ImportDraft、验证／投影遍历map、指纹序列化scratch、
以及外部调用方已创建输入的准入。allocator、stack、ledger
bookkeeping、Node／解码库工作集及GPU也不计入；不能宣称整个Host或RSS在2GiB以内。

规范资源准入回归验证独立Model／geometry／mip consumer、旧快照拒绝新分配、取消退款，
以及64实例／共享灯／四UV容量预测；证据见[规范所有权结果](../../docs/development/evidence/pathtrace-rt2c-2026-10-05/owners-results.json)。

[原始场景与来源元数据证据](../../docs/development/evidence/pathtrace-rt2c-2026-10-05/base-results.json)
记录独立consumer寿命、Unicode标签容量、内置工厂拒绝与三例Metal输出对照。

读回在CPU数组分配前调用正式layout入口，登记成功后才替换旧图像；TraceImage不可变Arc
在作业、降噪消息、renderer上传和导出之间共享。OIDN四个Rust buffer按实际capacity收费，
扩容时旧／新全量存储共同占用额度，输出clone另行预留；SDK内部存储仍排除。降噪上传
按最多4MiB chunk预留packed Vec；PNG转换的RGBA Vec从分配到编码结束保持租约。
PNG库、NPY小IO缓冲与驱动映射不属于上述数组计数。
见[图像预算证据](../../docs/development/evidence/pathtrace-rt2c-2026-10-05/images-results.json)。

来源选择消息是独立已登记的Arc<Vec<Choice>>，Pending／Applied界面只保有其owner或
来源元数据owner；成功与回滚均不再深复制标签。`cpu_json`在分配前扫描JSON结构，
按锁定serde_json的BTree／Vec／String布局预留raw Value树与解析scratch；覆盖导入器
raw树和来源元数据／choices解析，typed glTF、ImportDraft与后续校验仍另计。
拒绝会递归解析字符串的serde内部保留键（含转义拼写）。该上界依赖当前serde features
与Rust BTree布局，升级时须重新核查。见[来源选项证据](../../docs/development/evidence/pathtrace-rt2c-2026-10-05/choices-results.json)。


### RT2c Native 光栅与同镜头分屏

顶部模式选择复用现有设备与统一 ImageViewport 意图。光栅读取冻结的正式 Model／Material／
Blob／geometry proof；内置对象与舞台用现有工厂生成临时资源，不修改来源或项目作品。
外部 HDR IBL、原解析灯和预设灯都来自同一派生快照；没有隐藏的辅助光。光栅为直接灯光与
IBL近似，矩形灯无面积阴影，自发光不产生间接照明，不能视为光追同画质。

光栅单视图立即使用当前相机；分屏使用已发布光追帧的相机、裁剪、尺寸、背景／环境设置与
材质快照。导航中的低分辨率图也保持同一画幅。Host snapshot tag 是临时显示标记，非作者
Revision。两侧候选 target 绘制成功后同时注册；resize、上传 defer 与第二侧失败保留旧对图。
双缓冲目标和所有实际 GPU 提交仍经共享设备预算、FramePins 与 Host 上传 pump。

[Native 模式证据](../../docs/development/evidence/pathtrace-rt2c-2026-10-05/native-modes-results.json)
分别记录 CPU 所有权／控件回归、正式光栅相机／画幅的实际 Metal 像素测试、8 舞台与8灯组的
无窗口 RasterHost 运行，以及 wasm 编译。桌面锁屏阻止本轮 GUI 实际交互与视觉验收；
无窗口像素不能替代该验收。临时 RasterSource 子件已独立登记 CPU owner，正式 renderer
内部 packing／动态 encode scratch 仍不属于 Host CPU 账本，不能宣称全作业内存受限。


### RT2d 配方快照与回放

Native“输出”页新增“导出配方快照”；CLI支持 `--write-recipe NEW_FILE` 和 `--recipe FILE`。
[协议与用法](docs/render-job-snapshots.md)说明当前baseline-1/v1 envelope、来源与工具摘要、
完整camera／Stage／Studio／材质覆盖及原子新文件输出。快照、PNG均禁止覆盖既有路径，
请选择新文件名；NPY仍要求新目录。它不提供项目保存或作者材质写入。
[实际证据](../../docs/development/evidence/pathtrace-rt2d-2026-10-06/README.md)区分CPU、Metal、
CLI、controller捕获与尚未完成的GUI验收。source文件变化、算法／shader变化与混用CLI渲染
参数均明确拒绝；不用新来源替换旧快照。


### RT2e 接地环境背景

环境页支持接地天空盒及捕获高度／半径／地面高度／中心；仅改变可见环境。
CLI `--grounded height,radius,ground_y,center_x,center_z` 使用prepared相对世界坐标，
快照保存完整参数和rebase frame。光栅与光追共用 `dome-plane-v1` 投影，反射及环境选光不变。
[实际证据与限制](../../docs/development/evidence/pathtrace-rt2e-2026-10-06/README.md)包括透视／
正交、光栅、固定seed和启用配方回放；真实GUI及shadow catcher继续。


### RT2f 独立阴影接收层

环境页新增接收开关和高度；启用要求当前已应用无舞台、加载完成，并切光追模式。
若原背景为环境，启用改为透明；纯色／透明可直接使用。选实体舞台或环境背景会关闭接收层，
参数草稿仍保留。关闭后旧完整图仍可能含接收层，Split等待无接收层的新帧；光栅没有该能力。
同来源重载按f64原点差重定位，新来源按bounds拟合高度，失败回滚维持实体舞台互斥。

CLI：`--shadow-catcher ground_y --stage none --background transparent`（也支持white／gray／black）。
高度为准备后的相对世界坐标，完整快照保存显式nullable参数并严格回放；旧缺字段快照拒绝。
`--capture-npy`启用时增加 `shadow-catcher-udc.npy`，U/D为白色Lambert表面无遮挡／被挡
出射辐亮度的Rec.709加权标量 `Y(E)/π`，C为接收覆盖率；三者按全部primary样本平均，
U/D不除以C，保持原beauty coverage。新QA metadata为schema version 2，纠正旧版的irradiance
误名，数组数值／布局不变。它是直接光中性黑阴影，无反射／间接光，也不删除源地面。
当前receiver统计未降噪，64SPP示例仍有可见噪声，不能作为最终输出质量验收。

[RT2f证据与示例](../../docs/development/evidence/pathtrace-rt2f-2026-10-06/README.md)记录
实际Metal beauty／guides不变、Opaque／Mask／Blend与透视／正交、透明合成、CPU/GPU输出、OIDN保留、
controller冻结与重放及旧发布帧能力门禁。79项Arena（含5项无Window硬件用例）通过；
共享Native／wasm与格式／依赖检查分别记录。桌面锁屏仍阻止实际Native点击与重开验收。


### RT3a 浮点实际样本guides

GUIDEs从实际beauty首次命中产生，原始线性NPY含同SPP box平均albedo／signed world normal，
背景为0且不normalize法线均值。移除中心单样本与量化路径，不改变颜色RNG。GPU Pixel80，
CPU数组仍44B/pixel，开启receiver再加12B；设备与consumer限制保持。
快照renderer profile带 `primary-float-guides`，旧算法快照明确拒绝；重导出将receiver高度更新
到实际重基帧，避免再次回放改变世界接收面。

[RT3a量化与真实图片](../../docs/development/evidence/pathtrace-rt3a-2026-10-06/README.md)：
Rover固定源／镜头／灯光，16／64／256SPP各8个seed的24组raw beauty逐字节相同；相对自身
1024SPP参照，guided输出平均PSNR分别提高约1.04／1.39／1.49dB，固定镜头seed方差却增加
约16%／13%／4%。范围仅此数据集，未证明
所有材质／细线或独立能量无偏；纹理仍LOD0，完整RT3继续。实际OIDN只降RGB且保留alpha、
原始guides和接收统计。RT3a基线aux未经预滤波；RT3b新增可选模式见下。Native桌面交互仍未验收。

### RT3b 可选辅助预滤波

同一CPU worker按albedo、normal、beauty顺序同步执行，辅助图在worker副本上原位滤波；
不增加Rust图像数组，SDK内部存储不包含在Rust容量预算内。缺少albedo时保持RGB-only；
仅有albedo时执行一次辅助pass，所有有效辅助pass成功后才标记clean。每次请求重拷贝原始guides。
取消／SDK错误清除回调并销毁全部filters，保留device及Rust容量；下次重建。

参数DTO与严格快照明确区分 `off`、`oidn`、`oidn_prefiltered`，第三种模式不会被旧二进制静默接受。
选项变化退休旧请求并递增revision，快速来回切换不会把旧取消记为当前失败；新结果成功排队后
取代尚待处理的raw恢复，避免预览停在raw而导出使用降噪结果。

[实际画质／成本与回归](../../docs/development/evidence/pathtrace-rt3b-2026-10-06/README.md)记录
Rover256²、16／64／256SPP各8seed的对照；默认保持关闭。误差改善不代表所有细节、运动场景
或独立物理偏差已验收，完整RT3继续推进。


### RT3c 完整来源链与primary纹理过滤

只读Trace适配保留所有正式mip；显式作者多级链不补尾。base-only且sampler开启mip时按用途派生，
min／mag独立，mip=None保持level0。所有用途变体的完整float链与HDR共同受8,388,608 texel限额。
primary alpha可见性、surface与guides共用相机邻接射线的footprint；不增加随机数消费。

[CPU／实际Metal／Rover对照](../../docs/development/evidence/pathtrace-rt3c-2026-10-06/README.md)
含NPOT面积盒、作者链共享、trilinear、Mask／Blend、透视／正交及非均匀缩放的细长三角。
secondary／shadow／emitter仍LOD0，无Mask coverage或normal方差补偿；质量档和完整RT3继续。
桌面锁屏仍阻止实际GUI验收。

### RT3d 用途正确缩放与纹理质量

Native的纹理质量可选512／1K／2K／原始尺寸，CLI用`--texture-edge 512|1024|2048|0`。
档位变化从原始文件重新准备，保持已应用视角；取消／失败恢复旧档位与来源。源相机按原始摘要、
scene/node、pose和projection重新限定，否则保持pose并标记Custom。

颜色（含specular color）先解sRGB再面积box，编码回sRGB；normal／MR／occlusion、specular weight和alpha线性box。共享图按用途
逐槽重绑，保留TextureInfo、transform、sampler和材质因子。未缩小PNG／JPEG保留编码，WebP转PNG。
完整用途链计入既有6Mi转换预算，HDR仍由正式8Mi共同上限校验；超额拒绝，不自动降档。
正式导入器的缺省minFilter为linear／mip=None，不强制给作者采样器开启mip。
转换profile为`gltf-prep-v4;usage-box=linear-color-data-ior-specular;raw-pbr=strict-f64;resize=rgba8-only`前缀；
IOR／Specular extension因子和TextureInfo保留，旧GLB配方严格拒绝。

[实际四档Metal配方重放与Rover结果](../../docs/development/evidence/pathtrace-rt3d-2026-10-06/README.md)
包含Node／controller回归；复杂Rover仅512通过预算，1K／2K／原始尺寸明确拒绝。
Native窗口仍待解锁验收；不是全面纹理画质或Mask coverage验收。

### RT4h 显式存储布局与原生回放

“输出”页可选择 Compact4（默认）或 Extended8；后者要求当前设备已经启用至少8个
compute storage binding，不足时禁用并明确说明。切换共享已准备来源，不重新导入或建立BVH。
候选作业的资源准入、创建和材质配置失败时保留原作业；成功后重置采样，首张完整预览注册前
保留旧图，并分别显示作业和画面的实际布局。导出配方冻结当前作业ABI，CLI严格按该ABI回放。

[实现与实际Native证据](../../docs/development/evidence/pathtrace-rt4h-2026-10-07/README.md)
包括四／八槽往返与同镜头分屏、768²64SPP GUI→CLI PNG／配方逐字节一致，以及设备不足、
预算不足和材质配置错误的回滚。异步GPU验证／device loss仍沿用作业失败路径；没有运行浏览器GPU。

同设备重建作业已复用正式资源池中的不可变trace与display支持资源，来源上传仍逐作业完成；
[RT4i实测与边界](../../docs/development/evidence/pathtrace-rt4i-2026-10-07/README.md)说明小场景
初始化收益、租约和缓存留存。M42已补齐缓存版Rover真实启动、四／八槽往返、Split及GUI→CLI
逐字节回放；输入p95、Cell Web与物理device loss未验。
