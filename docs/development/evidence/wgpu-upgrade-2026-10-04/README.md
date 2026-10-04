# wgpu 升级验收

2026-10-04；源码基线 `main@c073af81`，开始时工作树干净。按用户要求将主工作区和独立
`arena/raytrace` 工作区升级，并在验证完成后主动提交；没有更新 Rust 工具链或无关第三方版本。
当前版本以根及 raytrace Cargo manifest / lock 为准，[解析结果](versions.json)记录本轮两个
锁文件的 wgpu/naga 系列均为30.0.1及生成Wasm的SHA256。root共享依赖继续由子包继承。

## API 适配

依据[官方主版本迁移说明](https://github.com/gfx-rs/wgpu/releases/tag/v30.0.0)与
[补丁版本说明](https://github.com/gfx-rs/wgpu/releases/tag/v30.0.1)，并核对下载的锁定crate源码：

- 成功提交帧后由同一设备的`Queue::present`呈现，保留原有提交失败处理。
- Surface显式使用`SurfaceColorSpace::Auto`；adapter保留`apply_limit_buckets=false`。
- 顶点buffer layout使用`Some`，保持已有slot、stride与attribute不变。
- `get_mapped_range`改为Result：图集生成沿已有Result返回错误；缩略图、时间戳和raytrace
  读回失败先unmap再返回原错误通道；GPU测试/capture helper保留明确expect断言。
- 保留WGSL/WebGL features和DX12 windows约束，没有启用新的HDR、mesh shader或ray query能力。
- 当前说明去除旧版本现状；raytrace批准设计的29系列基线保留并标明后续升级。

[依赖更新原始记录](update.log)、[独立工作区更新](raytrace-update.log)和
[最初API编译错误](check-initial.log)保留；初始错误是迁移前结果，最终通过以下列终态日志为准。

## 编译、测试和 GPU

| 验证 | 结果与记录 |
| --- | --- |
| 主工作区全目标 | `cargo check --locked --workspace --all-targets`，[通过](workspace-check.log) |
| 独立raytrace全目标 | `cargo check --locked --manifest-path arena/raytrace/Cargo.toml --all-targets`，[通过](raytrace-check.log) |
| Web共享调用链 | `cargo check --locked -p cell_editor -p render --target wasm32-unknown-unknown`，[通过](wasm-check.log) |
| Render lib及真实像素 | [128 lib通过/15忽略、外部图像7、共享图集1、静态Scene42、矢量合成4通过](render-tests.log) |
| 显式ignored GPU | [矢量MSAA 1](vector-msaa.log)、[渐变1](vector-gradient.log)、[流式资源/取消1](streamed-gpu.log)通过；均实际running 1 test |
| 受影响调用方 | [材质工作室GPU 1项](asset-preview-gpu.log)通过 |
| 原生应用 | [构建并生成独立QA包通过](native-package.log)，`target/qa/wgpu-upgrade/Cell Editor.app` |
| Web应用 | [Trunk --locked构建通过](web-build.log)，匹配wasm-bindgen 0.2.128 |

合计186项相关测试通过，包含Metal实测，非全workspace测试通过的声明。机器为Apple M4，
GPU像素验证涵盖PBR/蒙皮/阴影/透明/生成Mesh与Line、UI alpha/atlas/MSAA和资源生命周期。
本轮未重复执行无关的全App业务测试。workspace检查只有原db测试模块未使用导入警告。

独立raytrace实际运行：`cargo run --locked --manifest-path arena/raytrace/Cargo.toml --bin headless --
--scene cornell --size 64 --spp 1 --out target/qa/wgpu-upgrade/cornell.png --timeout 60`。
[原始结果](raytrace-smoke.log)：Metal Compute、GPU validation及读回完成，源码中的零invalid
samples和finite HDR校验均通过；输出[真实64×64 PNG](cornell.png)。1 SPP仅是运行烟测，
不是图像质量或性能基准；0.897s包含CPU/GPU/读回，不是GPU timestamp。

## 实际窗口与浏览器

- Native独立bundle `dev.cell.wgpu-qa` 首次按路径连接超时，随后bundle id连接成功。
  Raise后可见完整Workbench；通过原生窗口zoom动作改变尺寸，仍正常呈现，然后恢复。
  未打开用户项目，退出后Apps inventory确认`isRunning=false`。
- IAB实际载入最终Wasm，WebMCP：`ready=true, stage=ready, error=null`。
  打开原隔离`ParametricWebQA`和已有Scene，5个实体显示；可见灰色PBR Cube、选中Grid及Gizmo，
  Inspector长度仍12m。普通Canvas输入选择与适应场景可操作，warn/error日志为空。
  打开工程时一条临时Busy状态随后自行恢复，未为此引入无关项目编辑修改。
- 实际截图为工具观察，本轮没有归档浏览器/原生窗口截图为文件；PNG仅是Compute输出。
  浏览器使用默认1280×720，没有固定视口；临时页面、HTTP测试进程和原生QA应用已关闭。
- 未在Windows/Linux实机运行，未单独强制验证WebGL2 fallback，不能把Metal与浏览器结果外推到这些后端。

[环境/LFS](environment.log)、[依赖树](dependency-tree.log)、[依赖边界](dependencies.log)、
[格式](fmt.log)、[独立工作区格式](raytrace-fmt.log)、[文档](docs.log)及`git diff --check`通过。
