# Cloth Lab

Cell 的独立布料和软体实验台。本目录有独立 Cargo 工作区；依赖仓库已锁定的 Rust 和 vendor wgpu，但不加入根工作区，不改 Cell 编辑器、渲染器、根清单或 CI。运行本实验的两个程序化样例不需要下载 Cell 的 Git LFS 资源。

## 运行

在 Cell 根目录执行：

```bash
cargo run --manifest-path arena/cloth_lab/Cargo.toml --locked
cargo run --manifest-path arena/cloth_lab/Cargo.toml --locked -- --preset jelly
```

| 操作 | 按键 |
| --- | --- |
| 选择覆球 / 果冻 / 折布 | 1 / 2 / 3 |
| 在折布中开启 / 关闭自碰撞并从同姿势重放 | H |
| 暂停 / 暂停时前进一步 | Space / N |
| 重置物理 / 重置镜头 | R / C |
| 切换缎面 / 棉布物理预设并从同姿势重放 | M（覆球与折布）|
| 旋转镜头 / 缩放 | 右键拖动 / 滚轮 |
| 抓取可见表面的顶点 | 左键拖动；暂停时用 N 推进 |
| 退出 | Esc |

## 入口与验收

```bash
# 纯 CPU，不创建窗口，不需要 GPU；1200 tick = 20 秒模拟时间。
cargo test --manifest-path arena/cloth_lab/Cargo.toml --locked --no-default-features
cargo run --manifest-path arena/cloth_lab/Cargo.toml --locked --no-default-features \
  -- --steps 1200 --preset drape
cargo run --manifest-path arena/cloth_lab/Cargo.toml --locked --no-default-features \
  -- --steps 1200 --preset jelly

# 使用与窗口同一套布料/软体材质与光照做离屏截图；需要可用的 wgpu 适配器。
cargo run --manifest-path arena/cloth_lab/Cargo.toml --locked \
  -- --preset drape --fabric cotton --steps 180 --capture drape.png

# 供图形环境的实际窗口冒烟使用；自动关闭，不需手动发键。
cargo run --manifest-path arena/cloth_lab/Cargo.toml --locked \
  -- --preset jelly --window-frames 120
```

`cpu_p95_ms` 为 CPU 单个 60 Hz 物理 tick（包含子步）的单次运行墙钟分位数，不是 FPS、物理 GPU 时间或渲染时间。比较时固定编译配置、机器、网格和步数。`--capture` 拒绝覆写同名文件。工作区内默认的 Cargo 生成物不应提交。

## 当前实现与限制

- **覆球**：三角布片，按 UV 方向的经纬拉伸、对角剪切、两跳距离近似弯曲，解析球与地面接触和摩擦。两档材料是演示参数，并非实际布料标定；切换时共享同一网格与初始形态。覆球沿用 M1 的解析碰撞，未启用自碰撞。
- **果冻**：实际四面体内部离散，用边约束与局部有符号体积约束。不是壳压力，也不是完整超弹性 FEM。当前只和地面接触，两个样例不发生双向耦合。
- **调度**：60 Hz 固定 tick，四个物理子步；窗口落后时每帧最多追 4 tick，暴露丢弃 tick 而不无限补帧。窗口仍用 CPU。另有只支持覆球的无窗口 WGSL 求解对照，不接管窗口或果冻。
- **显示**：实时三维视口、可旋转光照对照；项目不依赖新贴图或第三方模型。当前入口为原生桌面及离屏 PNG，未承诺浏览器或真实性能指标。
- **独立边界**：进一步的 GPU 求解、自碰撞和渲染接入都在本目录开发；若公共 API 不能满足，先记录缺口，不直接改公共引擎。

接下来验证硬件 GPU 的分段计时，再接 GPU 实时视口、分离模拟/渲染网格、气囊和双向果冻落布。

### 离屏回归

有图形适配器时手动运行像素回读测试，测试开发路径与相机固定：

```bash
cargo test --manifest-path arena/cloth_lab/Cargo.toml --locked \
  --test offscreen -- --ignored --nocapture
```

Linux 无窗口软件对照可加 `EGL_PLATFORM=surfaceless LIBGL_ALWAYS_SOFTWARE=1 WGPU_BACKEND=gl`。
采用的是同一材质与阴影管线，不代表原生窗口交互、Mac GPU 帧时间或 Web 已验收。


## 第二阶段：覆球 GPU 对照与 CPU 折布

```bash
cargo run --manifest-path arena/cloth_lab/Cargo.toml --locked \
  -- --preset drape --fabric satin --backend compare --steps 60
cargo run --manifest-path arena/cloth_lab/Cargo.toml --locked \
  -- --preset drape --backend gpu --steps 60 --capture drape-gpu.png

# 固定设置的对照截图（含同一个初始折布、光照和镜头）
cargo run --manifest-path arena/cloth_lab/Cargo.toml --locked \
  -- --preset fold --steps 60 --capture fold-on.png
cargo run --manifest-path arena/cloth_lab/Cargo.toml --locked \
  -- --preset fold --steps 60 --no-self-contact --capture fold-off.png
```

- **GPU XPBD**：上传一次初态与约束，分批编码，最后只回读一次。静态边按顶点互斥着色，依序求解各色；不在同色并发写一个顶点。只支持无交互的覆球场景，含球/地面碰撞，不含自碰撞或四面体。默认 CPU 串行顺序不变；`compare` 同时报告同着色顺序 CPU 与默认 CPU 的 RMS/最大位置误差。有限迭代下，默认顺序和并行着色顺序不是同一数值轨迹，不能互相代换。软件 Vulkan 回读用来验证正确性；初始化、计算和回读的总墙钟时间不是 GPU 分段时间或实时 FPS。
- **折布自碰撞**：在 17×17 逻辑网格中实测 18 mm 的双层分离目标；扫掠包围盒网格生成候选，测试非相邻的顶点/三角形和边/边，结合旧位置做轻量侧向恢复。检测不是精确连续碰撞检测。候选有显式容量；超过时整步回滚并计数，不静默截断。两层贴地时的投影顺序仍允许局部压缩，不能保证全表面严格 ≥18 mm。未加入自接触摩擦、布料间多对象耦合或缝合。
- GPU 原型目前只在命令行运行一次，最长 240 tick；Windows/macOS 实机、Web 和原生窗口交互还未验证。CPU 折布实时开销单独记录，不拿软件适配器时间推断硬件加速比。

### 第二阶段验证记录（Linux 云机，软件适配器）

- 软件 Vulkan（lavapipe）与同着色顺序 CPU 在 1、32、60、180 tick 的两种材质 RMS 与最大误差均低于输出分辨率（0.00000001 m）。软件 GL（llvmpipe）同序仍随时间漂移：60 tick 的缎面/棉布 RMS 约 9.61 / 12.06 mm，180 tick 约 23.70 / 40.31 mm。两个后端接触后终态最小顶点到球面间距约 9 mm。默认顺序 CPU 即使在软件 Vulkan 上也会形成不同的褶皱；这些结果不构成跨平台逐点保证，所以 GPU 不替换默认 CPU。
- 这版 12 个颜色、164 次 dispatch/tick。跨色的同步和启动成本要在真实 GPU 上测；软件后端测试不作加速比。下一步用分段时间和同质量回归判断要不要合批。
- 折布的回归检测内区顶点和下层三角的垂直间隙，不是全表面无交叉证明。开启自碰撞后，第 90 tick 的 52 个内区采样点最小间隙为 17.785 mm（关闭为 0）；第 240 tick 仍在覆盖区的 41 个采样点最小间隙为 17.665 mm。Release 下 240 tick 无回滚或溢出，开启的 CPU tick p95 约 2.86 ms。

## 第三阶段：GPU 驻留视口（实验）

```bash
# 原生窗口默认 CPU；显式开启 GPU 覆球：
cargo run --manifest-path arena/cloth_lab/Cargo.toml --locked -- --live-gpu
# 用同一管线离屏验证；只回读最后一张图，不回读粒子：
cargo run --manifest-path arena/cloth_lab/Cargo.toml --locked \
  -- --live-gpu --steps 90 --capture drape-live.png
```

覆球场景按 `G` 可切换 CPU / GPU，切换或换材质会从初始姿势重演，不做跨后端状态迁移。GPU 覆球可以暂停/单步、旋转和缩放，不支持通过左键抓取；果冻和折布仍用 CPU。不支持计算着色器的适配器回退到 CPU，并在标题和日志提示。窗口获得可提交表面后才编码物理步，最大每帧 4 步；拿不到表面不推进 GPU 模拟时间。

GPU 路径的 XPBD、法线重建、变形顶点流、阴影和背面材质走同一设备。拓扑和初始状态只在创建/重置时上传，窗口中粒子不回读、CPU 不重算变形法线也不逐帧重传变形顶点。镜头更新仅上传视图常量；暂停后的镜头旋转复用变形网格和阴影。离屏专用入口只读回最后一帧 RGBA，不能拿离屏总耗时当作硬件帧率。

OpenGL 和 Vulkan 的阶段诊断必须单独运行，读回会刻意插在各阶段间，不纳入计时：

```bash
# Linux 需要可用的软件或硬件 GL 与 Vulkan 两者
cargo test --manifest-path arena/cloth_lab/Cargo.toml --locked \
  --lib trace_vulkan_gl_first_sweep -- --ignored --nocapture
```

相同输入在首次预测一致，随后在距离约束阶段先观察到约 0.06–0.17 μm 的差异，早于接触投影；这缩小了排查范围，尚不能单凭该实验证明哪个浮点优化造成长期漂移。默认 CPU 仍保留。没有承诺 GPU 自碰撞、四面体或硬件实时性能。

折布另有独立三角面审计，不借用求解器的碰撞候选表。它按输出 tick 检查非邻接三角形，用合成穿插校验检测器。启用自碰撞时，0～240 共 241 帧没有观察到横穿、近共面面积重叠或边界触碰，最近距离约 15.0 mm；关闭时 226 帧出现近共面面积重叠。目标间距仍是 18 mm，瞬态允许压缩；此检测不覆盖 tick 之间，不能当作连续碰撞保证。

## 第四阶段：气囊与果冻落布

窗口按 `4` 进入气囊，`↑/↓` 调整充气目标、标题显示实际体积；按 `5` 进入果冻落布，`H` 按同一初态重放双向接触开/关。导轨是两条固定布边的显示标记，不是另外参与碰撞的刚体。两场景均用 CPU。

```bash
# 气囊：目标是初始体积的比例，不是 Pa。可用 0.60–1.45。
cargo run --manifest-path arena/cloth_lab/Cargo.toml --locked \
  -- --preset airbag --pressure-ratio 0.65 --steps 120 --capture airbag-low.png
cargo run --manifest-path arena/cloth_lab/Cargo.toml --locked \
  -- --preset airbag --pressure-ratio 1.38 --steps 120 --capture airbag-high.png

# 双向耦合：同一初始形状、相机、时间和布边固定条件；只改变接触开关。
cargo run --manifest-path arena/cloth_lab/Cargo.toml --locked \
  -- --preset coupled --steps 40 --capture coupled-on.png
cargo run --manifest-path arena/cloth_lab/Cargo.toml --locked \
  -- --preset coupled --no-coupling --steps 40 --capture coupled-off.png
```

- 气囊是两片共享缝边的闭壳，面积分配质量，XPBD 约束控制总体积，单次校正有限幅；不含四面体、气体流动或自碰撞屏障。120 tick 时目标 0.65 和 1.38 分别到约 0.650 和 1.378。体积检查并不证明没有局部交叠。
- 双向接触只对不同物体的顶点–面和边–边候选生效，位置修正按双方逆质量分配。仍用原四面体休止几何和弹性；为了悬布小样，果冻密度设为单体小样的 1/12，不是材质标定。固定布边不随重力移动，也不可拖动。演示的接触厚度为 25 mm，未覆盖严格 CCD 或所有场景下的无穿透。
- 示例回归使用同起点的开/关对照，观察布中心和果冻平均高度的变化；不是只看一边的碰撞或评估最终截图。两个新增样例没有改动 GPU 覆球的求解与派发。

Linux 云机 Release 单次 CLI 采样：第 40 tick，开启/关闭耦合时，缎面布中心高度约 0.883/1.328 m，果冻节点平均高度约 1.462/0.532 m，最低点约 0.899/0 m。两种织物的 180 tick 开启回归均无四面体翻转、回滚或候选溢出；总体积最坏相对偏差低于 1%。另一次缎面 240 tick 命令行，CPU 物理 tick p95 约 4.81/1.53 ms（开/关），不含窗口与渲染，不是实机帧率。

## 第五阶段：双层缝合布帘与移动胶囊

按 `6` 打开样例。两层布各用 15×15 网格，共 450 个节点、784 个三角面；56 道边缘缝线约束连接两层，30 个顶端夹点固定。前片和里料用不同颜色，顶杆仅显示支撑。移动胶囊按同一段脚本接近布帘、横向扫过再退回，随后停住。重复对照时固定材质、相机和模拟步。

单场景默认从胶囊一侧观看，以便同时看见施力物体和褶皱。缎面预设采用酒红色绒面式渲染（模拟参数仍为 Satin），棉布保留哑光织纹；胶囊的反射使用解析柔光板近似，不是实景 HDRI。布料、胶囊和展示底座共用实际深度阴影，底座仅作展示，不参与碰撞。`--stress` 保留原技术对照的视角和材质；其他场景及求解器未改。使用 `--preset sewn --steps 112 --capture sewn-studio.png` 可复查接触时刻。

- `J`：切换胶囊碰撞并从起点重演。关闭后依然绘制同一路径的胶囊，便于看清反例。
- `H`：独立切换双层之间的接触并重演，不改变胶囊开关。
- `M`：换缎面/棉布；`R`：保留开关与材质，重播。只用 CPU，原有 GPU 覆球不受影响。

```bash
cargo run --manifest-path arena/cloth_lab/Cargo.toml --locked \
  -- --preset sewn --steps 112 --capture sewn-on.png
cargo run --manifest-path arena/cloth_lab/Cargo.toml --locked \
  -- --preset sewn --steps 112 --no-collider --capture sewn-off.png
# 只关闭层间接触，在同等胶囊动作下观察两层贴合：
cargo run --manifest-path arena/cloth_lab/Cargo.toml --locked \
  -- --preset sewn --steps 112 --no-layer-contact
```

胶囊按子步进行解析位置投影，并按运动方向计算相对摩擦；先后约束总体接受后，时钟才推进。胶囊自身是规定轨迹，不会被布反推。布层之间做跨层顶点–面与边–边接触，未启用每层内部自碰撞；也没有缝线断裂或严格的连续碰撞检测。独立回归量的是有限胶囊轴到布三角面的最短距离，不把只有顶点不穿当作布面不穿。

Linux 云机实际验证：对缎面/棉布逐个检查第 0～240 步的输出，开启胶囊碰撞时，两种布的 241 个输出时刻均未检测到三角面进入胶囊，最小表面净空 6.49/6.28 mm；关掉时两种布各有 135 个时刻出现布面侵入。胶囊解析投影在物理半径之外留 26 mm 网格安全余量，实测三角面的净空不等于余量。30 个固定点未动，56 个针脚的最大长度偏差 1.777/1.306 mm，无回滚或候选溢出。测试不覆盖输出时刻之间，也不证明其他动作无穿透。Release 缎面一次 240 步测试，开胶囊与层间接触的 CPU 物理 tick p95 约 5.44 ms，不含渲染。

## 第六阶段：1 / 4 / 16 组物理压力测试

新增 `cloth_stress`，只计算 CPU 物理，不创建窗口、不做渲染或 GPU 读回。每组实例独立，同一初始状态并按相同脚本同时经历重接触阶段；一个计时样本包括在同一线程上顺序推进全部实例的一次 60 Hz 物理 tick（含子步）。结果不是显示帧率，也不代表实例之间互相碰撞。

```bash
cargo run --manifest-path arena/cloth_lab/Cargo.toml --locked --release \
  --no-default-features --bin cloth_stress -- \
  --preset sewn --fabric satin --instances 16 --warmup 70 --steps 120
```

- 输出 CSV 包括 p50/p95/p99、峰值候选、计时区间的接触投影次数、回滚和溢出。热身与状态校验不在计时区间；校验仍逐步读取位置的 f32 位模式和接触统计，确认测量的是同一场景表现。不同 CPU/优化等级不能预设为逐位相同。
- `--no-contact` 关闭层间接触，但保留缝合和移动胶囊，仅用于定位成本。它不是加速档，也不能用来和启用接触的版本计算加速比。
- 优化只改变宽阶段桶组织：同一个桶分别保存两物体的链，候选只扫描对方。仍按旧桶的总入链数计逻辑 probe，所以没有扩大预算或放宽回滚条件。候选顺序、窄阶段、物理参数、网格和渲染都不变。只对跨层、跨物体接触启用分链；单体折布保留原单链。跨物体桶从约 4 B 增至 12 B；缝合样例的 8,192 桶约多用 64 KiB／实例。
- 做跨版本 A/B 时，从 `259bcd7` 开独立工作树，只复制同一份 `src/bin/cloth_stress.rs`；两边分别用相同工具链和 `--locked --release --no-default-features --bin cloth_stress` 构建。运行 `python3 arena/cloth_lab/tools/compare_stress.py BASE_BIN OPT_BIN --cpu 6 --output result.csv`（Linux 按实际可用 CPU 选核，其他平台省略 `--cpu`）。脚本交替运行两端，逐项验证配置、校验值和接触计数，再报告每组多次测量的 p95 中位数。

### 本轮测量

Linux x86_64 云机 AMD EPYC 9V74，Release；两个二进制固定到同一逻辑核，交替运行。缎面缝合布帘 70 tick 热身、120 tick 计时，三次 p95 取中位：

| 实例组数 | 优化前 / 后 p95 | 耗时减少 |
| --- | --- | --- |
| 1 | 5.34 / 3.70 ms | 30.6% |
| 4 | 26.27 / 17.84 ms | 32.1% |
| 16 | 100.49 / 69.80 ms | 30.5% |

单组扩展对照（优化前 / 后 p95）：折布缎面 3.23 / 3.13 ms；果冻落布缎面 5.29 / 4.27 ms；缝合棉布 5.22 / 3.75 ms。这是本机短跑数据，折布的小幅波动不代表单链也被加速。

各组优化前后逐步状态校验和、候选峰值与投影计数一致，无回滚或溢出；GPU 路径和渲染设置未改变。1/4/16 是一线程顺序求解组，不是 1/4/16 并发或场景 FPS。

## 第七阶段：独立实例并行

```bash
cargo run --manifest-path arena/cloth_lab/Cargo.toml --locked --release \
  --no-default-features --bin cloth_stress -- \
  --preset sewn --instances 16 --workers 8 --warmup 70 --steps 120
```

- 默认 `--workers 1`，仍由当前线程顺序推进。显式选择 2/4/8 后才创建持久工作线程；实际线程数不超过实例数。每个线程处理固定的连续分组，跨线程交接的是已分配的 Vec 句柄，不克隆整份模拟状态，不逐步新建线程。
- 同一个实例的全部约束仍由同一个线程顺序执行；不同实例独立，不互相碰撞。等所有分组回传后才按原索引发布结果。线程失效不会发布半批状态；它不改变原有单实例物理回滚语义，压测仍把任一回滚或溢出视为失败。
- p95 包含本步的任务发送、各组求解以及等待最慢工作组的时间；热身、快照校验和渲染不计入。同一场景的校验值不包含工作线程数，便于直接比较逐步轨迹和接触统计。
- 使用 `tools/profile_workers.py` 对同一 Release 二进制跑完整矩阵：在同一 CPU 集合中轮换顺序，保留每次原始测量，拒绝数值或计数不一致。原本比较两个版本串行性能的 `tools/compare_stress.py` 同时支持旧 CSV 和默认单线程的新版 CSV。

复现本轮比较（Linux 上 `--cpus` 应按实际可用 CPU 修改；不固定 CPU 时省略该参数）：

```bash
python3 arena/cloth_lab/tools/profile_workers.py path/to/release/cloth_stress \
  --cpus 0-7 --instances 4,16 --workers 1,2,4,8 --runs 3 \
  --warmup 70 --measured 120 --output-dir result-workers
```

Linux x86_64 云机 AMD EPYC 9V74；同一 Release 二进制，同一逻辑核集合 0–7，缎面缝合布帘，70 步热身、120 步计时。以下是三轮各自 p95/p99 的中位数：

| 实例 | 请求 / 实际工作线程数 | p95 | p99 |
| --- | --- | --- | --- |
| 4 | 1 / 1 | 15.14 ms | 18.17 ms |
| 4 | 2 / 2 | 8.71 ms | 16.49 ms |
| 4 | 4 / 4 | 5.00 ms | 6.93 ms |
| 4 | 8 / 4 | 4.48 ms | 5.43 ms |
| 16 | 1 / 1 | 67.45 ms | 77.57 ms |
| 16 | 2 / 2 | 37.64 ms | 49.30 ms |
| 16 | 4 / 4 | 19.90 ms | 25.64 ms |
| 16 | 8 / 8 | 11.91 ms | 15.06 ms |

同规模所有变体逐步轨迹校验值和接触统计一致。四实例请求八线程仍是四线程，两行数字的差异不是新增并行性。单实例请求八线程实测退为串行，并保留 M6 同配置的校验值。当前是静态分块，重轻不均时会等最慢组，不能用上述结果推断混合工作负载或 Mac 实机显示帧率。

## M8 · 串行与工作线程池同屏对照

`--stress` 用同一套双层缝布、胶囊轨迹和 60 Hz **逻辑**步长，左侧串行，右侧指定工作线程池。每侧 1、4 或 16 个独立实例；对应位置用同样初态和交替的缎面/棉布预设。网格中的每块布都来自它自己的实际模拟状态。画面使用统一光照，省去跨格阴影，不模拟格子之间的碰撞。

```bash
cargo run --release --locked --manifest-path arena/cloth_lab/Cargo.toml -- \
  --stress --instances 4 --workers 4
cargo run --release --locked --manifest-path arena/cloth_lab/Cargo.toml -- \
  --stress --instances 16 --workers 8 --steps 112 --capture stress-16.png

# 只验证两组 CPU 轨迹/速度，不创建 GPU 设备
cargo run --release --locked --no-default-features --manifest-path arena/cloth_lab/Cargo.toml -- \
  --stress --instances 4 --workers 4 --steps 112
```

窗口中 Space 暂停，N 暂停时走一步，R 从原位重播，I 切每边实例数，W 切右侧请求线程数，Esc 关闭。改变组数或线程数会从同一初态重播并清空样本；实际线程数不超过实例数。每次刷新最多推进一对 tick，计算跟不上时不会追帧。两侧每个 tick 按位核对位置并核对接触计数、胶囊位姿与回滚；不一致或溢出即报错停止，不展示部分更新。

窗口标题与终端按左/右给出最近最多 120 个样本的 CPU 批次 tick p95，**包含线程交接与汇合，不包含一致性核对、上传、绘制或图像回读**。两侧交替先后运行，避免固定的顺序优势，但同一窗口内这些数字仍是演示，不是独立基准、显示帧率或 GPU 加速比。在需要可比的性能数据时使用 `cloth_stress` 与上一节的矩阵脚本。普通场景与 `--live-gpu` 不受此模式影响，Sewn 求解仍为 CPU。

## M9 · 单件布料：接触阶段与高速扫掠

单件 Satin、Release、70 步热身和 120 步采样的分段测量表明：边–边候选收集约占 Sewn CPU 步进 35–37%，占 Fold 约 52%。它是优先优化项，不是 GPU 或渲染耗时。Fold 的小拓扑用有上限的一环邻接位图代替线性邻居查询，候选顺序和预算不变；超过 512 顶点的大拓扑保留原查找。

Sewn 在顶点对固定轴平移胶囊的相对位移超过膨胀半径一半、且初态在胶囊外时，使用直线子步首交点防止顶点从两端都在外侧的情况下直接穿过。常速保留旧投影，没有实现旋转、三角面、低速擦边或通用自碰撞 CCD。合成的 7×7 内区高速测试，从旧版出射侧 -0.890 m 修正为入射侧 +0.272 m；固定点、最小面面积和缝线误差同时检查。四个普通材质／场景对照的位级轨迹、候选和投影计数一致。

## M10 · 果冻压板与回弹

按 `2` 进入果冻场景，`V` 切换压板并从初态重播。每 5 秒完成一次落稳、下压、停留、释放；`R` 保留压板模式。压板渲染底面与实际单向接触面同高，支架只是展示。压板是规定轨迹的刚性边界，不是力传感器，也没有把果冻顶点规定为动画。其余果冻、耦合与布料场景保持原设定。

```bash
cargo run --release --locked --manifest-path arena/cloth_lab/Cargo.toml -- \
  --preset jelly --jelly-press --steps 160 --capture jelly-pressed.png
```

日志显示压板底高、果冻包围盒高度和最小有符号四面体体积比；标题显示压缩过程的实时诊断。实验使用现有局部体积约束，保持总量不是每个单元不会变形的保证。


## 07 · 四向揉布

窗口按 `7`。从一块 3.1 m × 3.1 m 的布开始，两对侧向压力面错峰收拢并轻微转动，布边先被抬起，褶皱向中心叠合，再由带弧度的上压面揉成团。橙色 / 蓝色鞋标出两组侧向力，悬空虚线标出上压面；它们是压力面的观察标记，不是用可见小鞋当有限宽度碰撞器。

- `R` 重演，空格暂停，暂停时 `N` 单步，右键拖动和滚轮看细节。`M` 切换缎面 / 棉布后重演。该演示不开放拖拽，方便复现同一段外力。
- 同一张 19×19 布网格由 CPU XPBD 推进；沿用局部布层自碰撞。运动不是预制网格动画，压头是预设轨迹，不模拟机器-布双向受力，不等同于完整 CCD，也不保证所有极端参数下零穿插。
- 终态仍由压力面保持，不代表撤掉外力后会永久保持布团。

```bash
cargo run --release --manifest-path arena/cloth_lab/Cargo.toml -- --preset crumple
cargo run --release --manifest-path arena/cloth_lab/Cargo.toml -- \
  --preset crumple --steps 310 --capture crumple.png
```

## 08 · 布角先着地

窗口按 `8`。一块 2.55 m × 2.55 m 的布从略微倾斜、带少量初始弧度的位置静止释放，没有球、夹具或顶点动画。重力和局部法向空气阻力使布下落，最低的角先碰到有摩擦的平地，随后褶皱展开、余振衰减。局部阻力是静止空气近似，不求解流场；地面接触与布层自接触仍是实验室的 CPU 参考解。

- `R` 从同样的初始姿态重演；空格暂停，`N` 在暂停时单步；`M` 可比较缎面和棉布。
- 标题的贴地数是处于接触带上方 3 mm 范围内的节点数，不是精确接触面积。
- 以初次落地的帧与最终静止的帧作对照，不把落地前后换成关键帧或预制模型。

```bash
cargo run --release --manifest-path arena/cloth_lab/Cargo.toml -- --preset floor-drop
cargo run --release --manifest-path arena/cloth_lab/Cargo.toml -- \
  --preset floor-drop --steps 51 --capture floor-drop.png
```
