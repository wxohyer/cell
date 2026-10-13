# 内燃机课件 3D 实施与验收记录

依据[八步实施计划](engine-courseware-3d-plan.md)。2026-09-10 用户批准开始实施，最后统一验收。
验证范围为 macOS + Metal，以及 WebGPU/wasm32。两端共用 `render::three_d` wgpu 渲染代码。
当前源码基线为 `a970031`，此前 S1/S2/S4 基础提交为 `26fd3e0`、`d7e89d8`、`6132abe`。

| 阶段 | 实现 | 自动化 | 原生运行/画面 |
| --- | --- | --- | --- |
| S1 导入与测试底座 | 已接入 | `cell_3d`、`cell_3d_tools`、`cell_project`、`db`、`scene_editor` 相关回归通过；S1 生成器通过保存重开与缺依赖保护 | 已生成真实项目；Cell Editor 已打开项目并看到 `Main.scene`；Metal 导入像素仍标为待验收 |
| S2 灯光与显示基础 | 已接入 | 物理灯光 5/5；Metal `static_scene_gpu` 11/11；`cell_editor` 库测试 230 通过、3 个显式 GPU/性能用例忽略；render/cell_editor wasm32 编译与 WebGPU 测试二进制生成通过 | Apple M4 / Metal 已取得 GPU 回读；WebGPU wasm 已进入 Safari headless，但 WebDriver 被 SIGKILL、HTTP 500 阻塞 |
| S3 PBR 与环境照明 | 基础贴图接入 | 共享 wgpu 材质绑定已覆盖 baseColor、metallic-roughness、normal、occlusion、emissive；固定 Metal 回归通过；wasm32 编译通过 | IBL/HDR 预过滤与 BoomBox 五贴图实际案例待继续验收 |
| S4 MatCap | 已接入 | MatCap 视空间法线采样加入 `static_scene_gpu`，与 PBR 切换回归通过 | Apple M4 / Metal 画面已验证；WebGPU 测试二进制可生成，浏览器执行受 Safari WebDriver SIGKILL/HTTP 500 阻塞 |
| S5 节点动画 | 运行内核、GLB 导入、预览会话与验收工程已接入 | `cell_3d::animation` 覆盖 STEP/LINEAR/CUBICSPLINE、循环/停帧/seek/暂停/单步；Animated import 可把授权 GLB/glTF buffer 的节点 TRS clips 生成为 Animation 资源；ScenePreview 已提供按实例播放/暂停/单步并将 Pose 作为瞬时投影覆盖；`generate_s5` 已通过 `05-node-animation.cell` 的正式导入、Animator、保存重开与姿态检查 | Metal/WebGPU 实际动画画面与录屏待验 |
| S6 骨骼动画 | CPU/GPU 蒙皮、glTF Skin 解析、Model v3 与静态投影已接入 | `cell_3d::skinning` 覆盖 Skeleton 稳定关节顺序、父级环检测、逆绑定矩阵、四影响权重、关节索引边界与 CPU 混合测试；`cell_3d_tools` 可解析授权 buffer 中的 joint hierarchy/inverse-bind 与 JOINTS/WEIGHTS；Metal 加权 palette 变形回读 1/1，静态 GPU 回归 12/12；`generate_s6` 已通过 `06-skeletal-animation.cell` 的 Model v3、rest pose、保存重开检查 | RiggedSimple/Fox 工程画面、浏览器 WebGPU 与姿态录屏待验 |
| S7 机械预演 | 机构公式、教学 Clip 与独立工程已接入 | `cell_3d::mechanical` 覆盖 720° 四冲程、曲柄/连杆约束、阶段和教学时钟；`generate_s7` 已通过正式 Animated import、Animator 绑定、阶段采样、保存重开，生成 `07-engine-courseware.cell` | Metal/WebGPU 实际机械画面与 Blender 外观资产替换待验 |
| S8 综合交付 | 核心代码与验收生成器已收敛，进入证据汇总 | macOS Metal 包级测试、加权 GPU 蒙皮回读、wasm32 编译、S5/S6/S7 生成器和静态 GPU 回读已通过；浏览器 WebGPU 执行与原生交互仍受外部运行条件限制 | 需补齐可运行环境后的画面、录屏和综合验收报告 |
| S9 用户模型材质库 | 已接入用户提供的 1k glTF 测试模型 | `generate_model_library` 通过四个 glTF 的外部 BIN/JPEG 导入、材质/贴图资源发布、场景投影和保存；bounds 校验兼容 f32 顶点与 f64 JSON 往返误差 | Blender `.blend` 仅保留来源证据；原生/WebGPU 画面待验 |
| S10 发动机四冲程 MVP | 已接入 `CELL_Engine_Animated.glb` 的最小教学工程 | `generate_engine_mvp` 通过动画 glTF 导入、`Cycle_720`/`Intake`/`Compression`/`Power`/`Exhaust` 五个片段、Animator 绑定和关闭重开；教学范围冻结为单模型 + 阶段播放 | Blender 特效、CFD、材质动画和实际画面待验 |
| S11 用户发动机课件 | 已生成 `Petrol_Engine.cell`，原生播放已观察 | 真实 `Petrol_Engine_Reference_V3_PBR_Clips.glb` 经扩展预算导入；`Main.scene` 绑定五段动画，默认 `Cycle_720`；命令路径验证姿态变化与关闭重开，原生界面观察到播放、暂停和四冲程片段切换；见[交付检查](petrol-engine-courseware-delivery.md) | 独立 Metal 像素回读和浏览器 WebGPU 播放待验 |

## 2026-10-13 作者边界修正

上表保留历史基线。旧 S7 四冲程机构参考现仅位于 `cell_editor` 的
`three_d_acceptance::mechanical_reference` 验收夹具中，由测试或显式
`three-d-acceptance` feature 编译；`cell_3d` 不再导出课件专用机构 API。
当前交互课件的机械来源、教学时序和控制流程保存在项目 Animation、Effect 与 Blueprint 中，
制作入口见[当前交互课件方案](engine-interactive-courseware-plan-2026-10-13.md)。

## S1 当前变更

- `import_gltf_source` 复用已有 prepared graph 一次发布；保留严格自包含 GLB 入口。
  root 64 MiB、外部来源累计 128 MiB，转换保留原有 decoded/working/output 独立限额。
- Mac Host 保留已打开的包目录；逐级 `openat` + `O_NOFOLLOW`/`O_DIRECTORY` 防止路径和链接逃逸，
  `O_NONBLOCK` + 文件类型校验拒绝 FIFO 等特殊文件。包被改名后仍绑定原目录身份。
- 正式 Editor 的“导入模型”支持 glTF/GLB；“取消导入”请求取消而不丢弃运行中的项目任务。
- 项目创建走共享生命周期命令，Host 绑定权限；已发布但未打开的工程带明确回执，未知结果不盲目重试。
- `three-d-acceptance` feature 下新增 `cell_3d_acceptance` 工具。通过正式生命周期、导入与编辑 Command
  创建两个包装等价的命名装配体，并验证几何/像素一致、失败不改项目、保存关闭重开；不覆盖已有项目。

## 可复现入口与生成物

```bash
python3 scripts/three_d_acceptance_assets.py
python3 scripts/three_d_acceptance_assets.py --verify-only
cargo run --locked -p cell_editor --features three-d-acceptance --bin cell_3d_acceptance -- s1 exports/engine-courseware-acceptance
cargo run --locked -p cell_editor --features three-d-acceptance --bin cell_3d_acceptance -- s9 <output> <source-directory>
cargo run --locked -p cell_editor --features three-d-acceptance --bin cell_3d_acceptance -- s10 <output> /Volumes/App/ChatGPT/vis/engine-cell-v3
```

最后一条仅用于不存在的项目目标；已有工程保留，可换新的输出根目录重新生成。
产物位于 Git 忽略的 `exports/engine-courseware-acceptance/`：

- `projects/01-gltf-import.cell/`：选择目录打开，再打开 `Main.scene`。
- `sources/`：S1 生成器产生的自有 glTF/GLB、外部 BIN 与 PNG。官方 GLB/HDR 下载清单已写入实施计划，二进制下载和固定 hash 在对应阶段执行。
- `sources/CellImportFixture/`：自建 glTF/GLB、外部 BIN 与 PNG；无第三方模型版权内容。
- `evidence/s1/`：项目检查、包级测试日志与后续原生运行证据。
- `projects/09-model-library.cell/`：用户提供的 Camera、Vintage Microscope、Chemistry Set、Mid-Century Lounge Chair 四个 1k glTF 模型。
- `evidence/s9/`：用户模型导入、外部纹理、场景投影和保存检查；`wall_clock_1k.blend` 记录为待 Blender 适配来源。
- `projects/10-engine-four-stroke-mvp.cell/`：发动机动画 GLB 的单实体教学工程。
- `evidence/s10/`：五个动画片段、Animator 绑定、关闭重开和 MVP 范围记录。

Khronos 来源固定 `90d7ede14c7e280af263824604b427a1ca02cb66`，下载脚本锁定每个文件 SHA256/字节数。
来源准备通过有界下载、缓存复用、离线校验与异常保留回归；本次网络下载尝试因读取超时停止，
没有把不完整文件写入可用清单，也不等于 Khronos Validator 或 Cell 渲染验收。

## S1 运行证据

原生 `cell_editor_desktop` 已启动并通过项目选择器打开 `01-gltf-import.cell`，Project Browser 显示真实
工程目录和 `Main.scene`。当前截图证明项目可打开、资源树可见和 Scene 入口可选；它不替代 Metal 像素回读、
导入画面细节或完整交互验收。后续阶段继续按自动化、Metal、原生交互和目视四列补证据。
文档检查改为检查 Git 管理和未忽略的新 Markdown，避免将下载资源的上游 README 相对链接当成本仓库文档错误。

Web 当前证据：`cargo check --locked -p render -p cell_3d -p cell_3d_tools -p scene_editor --target wasm32-unknown-unknown`
与 `cargo check --locked -p cell_editor --target wasm32-unknown-unknown` 通过；`static_scene_gpu` wasm 测试可编译生成。
已用匹配依赖版本的 `wasm-bindgen-test-runner` 尝试 Safari headless，返回 `driver status: signal: 9 (SIGKILL)` 与 HTTP 500，
因此未把实际 WebGPU 浏览器执行记录为通过。
