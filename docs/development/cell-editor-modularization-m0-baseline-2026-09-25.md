# Cell Editor 模块化 M0 基线

2026-09-25。施工计划见[第三版方案](../architecture/cell-editor-refactor-plan-2026-09-24.md)。
记录起点是干净的 `main@9d57a931`，工具链由 `rust-toolchain.toml` 锁定为 Rust 1.90.0；
`Cargo.lock` 未改。此记录把当前可执行事实、已有缺口、运行界面基线和后续同输入比较固定下来，
不将文档或编译通过视为界面已重构。

## 当前功能归属与目标

| 现有所有者 | 迁移目标 | 不可改变的语义 |
| --- | --- | --- |
| `blueprint_editor/` 作者图/Adapter | `editor/blueprint/`，保留包名 | 图、Pin 身份、编译和 Project Command |
| `ui_editor/` 文档/Slot/Adapter | `editor/ui/`，保留包名 | 作者树、几何校验和 Widget 身份 |
| `scene_editor/` Scene/Prefab/资源 Adapter | `editor/scene/`，保留包名 | Scene/Prefab 作者关系、资源版本与授权 |
| app 的 `blueprint_*`、`project_controller/blueprint_author.rs` | `frontend/blueprint/` | Draft 确认只产生一条统一作品命令 |
| app 的 `ui_author_*`、`ui_widget_palette.rs`、`project_controller/ui_author.rs` | `frontend/ui/` | 预览输入不成为第二份作者正文 |
| app 的 `scene_*`、`project_controller` Scene 分支 | `frontend/scene/` | Scene 编辑与 Prefab/Effect/Gaussian 仍走同一 Session |
| app 的 Browser 行为与 `eui_project` 展示投影 | `frontend/resource_browser/` | 一套浏览选择/导航，EUI Widget 仍在 `eui_components` |
| app 的图片/模型/材质/特效预览及缩略图 | `frontend/asset_preview/` | 只读资源，Host 管唯一 GPU 提交 |
| Scene 内共用资源缓存/只读读取 | `editor/resources/` | 共享同一 CPU 数据与授权校验，不出现第二份 cache |
| app 私有 `EditorToolbar` 与通用前端桥 | `eui_components::EditToolbar` / `frontend/shared/` | 组件纯展示、Session 是唯一写入权威 |

`app/cell_editor/src` 当前约 91,896 行 Rust（含测试）。最大实现文件依次是
`project_controller.rs` 6,700 行、`blueprint_surface.rs` 6,222 行、`ui_author_view.rs`
5,503 行、`ui.rs` 4,537 行。行数只用于识别归属，不作为独立成功指标。模块迁出后，
新库不得反向依赖 app；动态前端不能各自创建 ProjectSession、Undo 或 GPU Device。

## 运行界面与交互基线

本轮 UI 的唯一外观基准是**当前程序实际渲染的画面**。以下三张 1600×1000 截图
通过当前 `cell_editor` 的 ProjectSession、保留式 EUI 与 Metal 渲染管线生成；GPU 验证通过。
它们是离屏画面，覆盖当前代码的真实布局及控件，但不替代原生窗口中的鼠标、键盘、
缩放和焦点验收。固定截图与对应源码提交后，后续阶段以同样工程、视口尺寸和截图入口比较。

| 当前领域 | 实际截图 | 应保留的界面事实 |
| --- | --- | --- |
| Blueprint | [运行截图](evidence/cell-editor-modularization-m0/blueprint-current.png) | 左侧 Blueprint Hierarchy/节点库、上方文档 Tab 和编辑工具条、中间网格画布、右侧属性、底部 Project Browser；当前节点选中发光与节点位置按此回归 |
| UI | [运行截图](evidence/cell-editor-modularization-m0/ui-current.png) | 左侧 UI Hierarchy/组件库、中间带标尺网格与浮动工具条、右侧布局属性、底部相同 Project Browser；当前空白文档和卡片密度按此回归 |
| Scene | [运行截图](evidence/cell-editor-modularization-m0/scene-current.png) | 当前场景层级、视口工具区、网格/模型/变换控件、属性与 Project Browser；以实际画面为准 |

以前的设计图只供历史查阅，不能作为 UI 实现或验收基线。三层模块结构的设计
必须从上面的实际截图和原生窗口出发，再以声明式模板实施；无意改变的现有
交互和视觉不得被旧稿覆盖。Scene 离屏截图中已见变换控件和 Inspector，模型
网格本身尚需原生窗口复核，不能把离屏结果解释为模型不可见的最终产品行为。

现有 [ViewportTools](../../eui_components/src/viewport_tools.rs) 已用 OverlayPanel 承载编辑
内容和一个 AnchorPanel 工具层，`tool_region_bounds` 报告真实工具区域。新声明式构建要
保留工具矩形阻断、空白穿透、分屏局部裁剪和受控捕获。UI 作品本身的隔离预览 UiScene
仍是运行布局环境，不与编辑器外壳层混淆。

## 环境与自动测试

- `python3 scripts/check_environment.py`：成功；追踪的 LFS 文件均为实体，
  `eui/assets/fonts/simsun.ttf` 为 10,499,104 字节；Native/Web 工具链可用。GPU/浏览器
  实际运行另验。
- `python3 scripts/workspace_dependencies.py --check`：成功；迁新目录和 crate 时必须更新
  `workspace-policy.json` 的正式边，不能把 `frontend/` 当 app 例外。
- `trunk serve --address 127.0.0.1 --port 8080` 首次无法启动：`Trunk.toml` 仍监视
  不存在的 `../../editor` 目录。M0 修正为当前真实的 `../../blueprint_editor`；M1 迁目录时
  再同步监视路径，防止 Web 热重载指向失效目录。
- Scene 工具区域测试的基线错误可重现：
  `ui::scene_drop_tests::prefab_drop_on_any_floating_or_anchored_tool_region_does_not_create_an_instance`
  原断言四个工具区域，现有主工具、Transform strip、View strip、导航和显示设置共五个。
  测试在任何拖放断言前失败。M0 将期望值改为五并对全部区域实际遍历；单项重跑通过。
- `cargo test --locked -q -p cell_editor --lib -- --test-threads=4`：579 通过、0 失败、
  28 ignored，187.77 秒；GPU/真实项目的显式 ignored 用例不因库测试通过而自动变为已验证。
- `ui::visual_regression::capture_full_cell_editor_blueprint_gpu` 和
  `ui::visual_regression::capture_scene_viewport_environment_gpu`：三张当前画面
  已用 Apple M4 Metal 生成，GPU validation 通过；Scene 离屏模型显示须在原生窗口再验。
- 修正监视路径后 `trunk serve --address 127.0.0.1 --port 8080` 完成当前源码 Web 构建；
  在浏览器打开本机地址，首帧显示当前 Workbench 空工程，启动状态工具返回
  `ready: true, stage: ready, error: null`。这仅证实启动与空工程，不覆盖三域 Web 编辑、
  保存重开、WebGPU 场景像素或交互延迟。
- `cargo build --locked -p cell_editor --bin cell_editor_desktop` 成功，二进制可启动且未报错；
  本次计算机操作接口无法绑定这个非 App bundle 命令行窗口，原生窗口交互/视觉仍待 M7 验收。

## 需要同输入重复的性能基线

| 工作负载 | 现有入口 | 迁移后对比内容 |
| --- | --- | --- |
| Blueprint 平移、缩放、拖动和属性提交 | `ui::blueprint_pan_perf::blueprint_pan_performance` 的 `perf`/smoke；Blueprint 延迟回归 | 输入到可见反馈、CPU/GPU 帧、布局与几何重建、Project 作者延迟 |
| UI 设计拖动/Inspector | `ui_author_preview::slot_update_tests::retained_author_drag_release` 与真实 UI 文档 | 每帧树克隆/完整校验次数、预览局部更新、提交/回显时长 |
| Scene 动画/资源读取 | `effect_performance_tests` 的只读工程入口和真实内燃机项目副本 | 授权 descriptor、payload IO/hash/decode、静态上传、动画准备与实际视口首帧 |
| Browser 缩略图冷/热 | 当前可见 192 px、16 MiB/128 项内存路径 | 磁盘命中、后台生成/失效原因、切 Tab/无关修改后的源读取与 GPU 重绘次数 |

基线与每个阶段必须在相同工程、优化级别、设备与显示预设下做至少五轮交错对照；
P50/P95/P99、最长帧及 CPU/GPU/磁盘资源量分开报告。当前现有指标并非完整的三域
端到端界面比较；未取得的样本标“未测”，不能用合成 Project 测试替代。

首个可复跑的 [Blueprint 200 节点平移 smoke 报告](evidence/cell-editor-modularization-m0/blueprint-pan-smoke.json)
来自 `CELL_BLUEPRINT_PAN_SMOKE=1 ... cargo test --locked -p cell_editor --lib
blueprint_pan_performance -- --ignored --nocapture --test-threads=1`，Apple M4 Metal，dev/test
配置，每场景 12 帧预热、60 帧采样。fit 视图的 CPU 帧 P95 为 5.63 ms、
输入至 GPU 完成 P95/P99 为 14.68/19.49 ms；鼠标拖动 P95 为 14.04 ms。
这只是一次合成图离屏 smoke，不是五轮稳定值，也不包含窗口显示/合成或项目落盘；
不得据此宣称端到端编辑时延达标。UI/Scene 交互、Web 和真实项目资源计数尚未测量。

## 后续阶段门禁

M1 先提交目录/依赖与模板装配、`EditToolbar` 等共用基础；M2 提升已有共享 CPU 资源并
核对设备池键/租约；M3 按 Blueprint、UI、Scene 子切片迁三个前端；M4 迁资源预览和
磁盘缩略图；M5 迁 Browser；M6 依据设计稿完善专属 Inspector；M7 实际 Native/Web
及性能/视觉总验收。每阶段只在其源代码、自动回归和适用的运行证据齐备后提交一次。
