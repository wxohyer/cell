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
