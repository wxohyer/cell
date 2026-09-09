# Scene 视口与 Gizmo 实施记录

批准设计见 [Scene 视口环境与 Gizmo v2](../../design/products/cell-editor-family/screens/scene-viewport-tools-v2.md)。
基线 `1cceb16`；分支 `codex/scene-viewport-gizmos`。用户要求一个阶段一个提交，最终将实际 Web 应用发布到 Sites。

| 阶段 | 内容 | 状态 |
| --- | --- | --- |
| 1 | GPU 天空、地面网格、多工具区域及图标 | 已完成 |
| 2 | 六方向导航与正交/透视 | 已完成；原生交互待解锁补验 |
| 3 | 完整 TRS prepared 编辑与 Inspector | 已完成；原生交互待解锁补验 |
| 4 | 平移 Gizmo 与事务手势 | 已完成；原生交互待解锁补验 |
| 5 | 旋转、缩放和通用工具 | 待实现 |
| 6 | 跨平台与状态验收、Web 构建与 Sites 发布 | 待实现 |

## 阶段 1

`StaticSceneRenderer::encode_with_environment` 增加可选的编辑环境；原 `encode` 保持清屏与静态模型路径。
天空与网格不创建 Scene 实体。网格是辅助参考线：不写深度，因此地下物体仍可见；顺序为天空、
opaque/mask、深度测试后的网格、原有 sorted Blend。相交透明模型仍受静态预览近似排序限制。

环境使用单独的每视图 uniform，按 encoder 顺序复制。网格相位先以 f64 对周期求余再上传，真实轴
不随网格周期重复。GPU 以有限的内部深度点求射线，兼容无限远投影；渐隐终点不超过有限 far，
应用观察相机为辅助网格扩展 far。线宽使用实际目标纹理/逻辑视口比值，包含 4096 clamp 后的比例。

`ViewportTools` 增加 AnchorSlot 工具区，保留原浮动主工具条的身份与偏好。Scene 左侧四种变换、
右侧四种视图工具先呈现禁用按钮与原因 Tooltip；功能按后续阶段接入。原命令仍保留，主条为右上
导航预留空间；换行后左侧工具下移，避免重叠。变换图标同步正式包的 16/20/24 版本。

### 验证记录

2026-09-10，macOS，Apple M4 / Metal：

- `check_environment.py`：通过；从已有本地 LFS 缓存实体化 7 个缺失资源；字体与锁定 metadata 正常。
- 库测试：cell_editor 188、eui_components 201、render 39 通过；5 项显式忽略另行执行所需项。
- 图标包 41 项通过；静态场景 8 项真实 GPU 回读通过；新增完整应用离屏捕获 1 项通过。
- Desktop（scene-demo）构建、wasm32 检查、fmt、242 份 Markdown 校验、图标生成检查、workspace 依赖检查与 diff --check 通过。
- 新 GPU 像素回归覆盖空场景、天空/网格差异、opaque 遮挡、无限远矩阵、拒绝输入和同 view 编码顺序。
- 完整 CellEditor 离屏捕获通过真实 ProjectSession 创建 Scene、导入 GLB 并实例化；生成物为
  `target/scene-viewport-validation/2026-09-10/p1/` 的空场景与模型图。
- 原生独立 `.app` 已启动新建的两立方体 Demo：点击层级选择、滚轮缩放、空白拖动旋转、适应场景、禁用工具拖动已实际操作；选择坐标和保存状态保持原值。
- 工具区禁止 Prefab 放置的回归覆盖原浮动命令条、左变换条与右视图条；新增释放时区域校验，避免工具上方发生作者修改。Scene 拖放相关 10 项回归通过，其中新增工具区排除与主工具栏移到底部后固定工具仍可见两个用例。
- Web 本阶段仅编译；浏览器交互与 Sites 公网发布在最终阶段执行。离屏图像与原生交互分别记录，均不冒充 Web 验收。

### 复现入口

```bash
cargo test --locked -p render --test static_scene_gpu
cargo test --locked -p eui_components viewport_tools::tests
cargo test --locked -p cell_editor capture_scene_viewport_environment_gpu -- --ignored --nocapture
```

## 阶段 2

每个 Scene 的 `OrbitCamera` 独立拥有投影模式、标准方向和观察尺度。六视图采用精确基向量，
顶/底视图分别使用 -Z/+Z 为上方。透视与正交切换保持焦点平面尺寸；平移、缩放、适应场景保留
方向和模式，有效自由旋转返回透视，零/非法输入不会切换。参考网格跟随标准方向选择 XZ/XY/YZ。

新增 `ViewNavigation` 是不依赖 render 的展示控件；六轴原生按钮具备标签、键盘操作、Tooltip，
远端先画、近端先命中，正轴实心、负轴空心。重叠端点通过再次点击当前方向反向，键盘仍可逐个
访问六方向。导航动作按所属可见文档路由。模型改变深度次序时，宿主使用会失效索引的 Widget 更新。

`Mat4` 补齐 RH 0–1 正交投影；逆矩阵采用 f64 消元、按相对行尺度选择主元并检查 f32 输出，
避免旧绝对阈值误拒绝大尺度正交矩阵。没有新增依赖、作者数据字段或迁移。

### 验证记录

2026-09-10，macOS，Apple M4 / Metal：

- 库测试 516 项通过：cell_editor 191、eui_components 204、math 80、render 41；5 项显式忽略。
- 9 项真实 GPU 回读通过，新增用例逐一验证六个正交方向都有可见参考网格、天空射线一致与有效 alpha。
- 相机测试覆盖六视图无镜像、透视/正交焦点尺度连续、顶底平移、缩放/适应、空场景、非法输入、
  大原点/大视域、网格矩阵可逆和正交射线平行。数学测试覆盖 0–1 深度、clip 往返、奇异和逆值溢出。
- 原生 UI 路由测试覆盖默认前后轴遮挡优先级、六按钮键盘操作、Tooltip、动画续帧、缩窗定位和相机输入隔离。
- 真实项目分屏测试覆盖非活动 Scene 导航、反向切换、独立投影、自由旋转和两个场景 author_revision 不变。
- Desktop scene-demo 构建、wasm32 检查通过；完整 CellEditor 离屏捕获 1 项通过，并人工查看生成的 Workbench 图。
- 生成物/日志位于 `target/scene-viewport-validation/2026-09-10/p2/`。第二阶段独立原生应用已启动，
  但 CUA 返回原始错误 “The Mac is locked and automatic unlock could not unlock it.”；已请求用户解锁，
  尚未完成本阶段真实窗口导航操作，不以离屏或测试结果替代。后续解锁后补验。

## 阶段 3

`SceneEditRequest::SetTransform` 与 controller 入口复用正式 `scene.transform_set`，保持既有
Project/Scene/Entity/Revision、权限、prepared、事务和恢复边界。完整局部 TRS 精确 no-op 不创建历史；
非法四元数、非有限值和零缩放拒绝，负缩放保留。Prefab placement root 修改不会写回源或另一实例。

Inspector 增加局部旋转 XYZ（度）和缩放，九个字段共享完整 Transform 草稿与一次结束提交。
平移/缩放不重算原始四元数；重新输入当前显示旋转或恢复原角度也保留原值。旧目标、取消和
预览失败保护覆盖所有字段。输入行保留当前深色样式并压缩间距，明确设置宽高。

数学层统一内禀 XYZ（qX × qY × qZ）正反转换，f64 helper 与既有 f32 API 共享实现，修复原
`from_euler_xyz` / `to_euler_xyz` 顺序不一致。正负极点选择 Z=0；近极点使用矩阵余弦避免过早
退化，负微小角度不因正余数舍入而丢失。无需数据迁移或依赖变更。

### 验证记录

2026-09-10：

- math 81 项通过；scene_editor 86 项通过（含完整 TRS、旧计划 Conflict、权限、无变化、
  非法输入、两个 Prefab 实例隔离、Undo/Redo、保存重开）；app 全库 193 项通过、3 项显式忽略。
- 最后布局修复后 Scene 输入/材质回归 15 项通过，含新增九个输入框实际尺寸检查。
- `cargo check --locked -p cell_editor --lib --target wasm32-unknown-unknown` 通过；
  `cargo check --locked -p scene_editor --test web_editing --target wasm32-unknown-unknown` 通过。
  现有 Web 持久化回归已加入旋转/负缩放与另一实例不变的断言，浏览器执行留到最终阶段。
- 一次扩大到 app `--tests` 的 wasm 检查遇到现有原生测试 `ui.rs` 导入 `project_picker` 的 E0432；
  该模块在 wasm 被 cfg 移除。未用原生测试模块冒充 Web 测试，正式应用与 Web 领域测试入口单独通过。
- Desktop scene-demo 构建通过；完整 CellEditor GPU 离屏捕获通过并查看最终图像，九个字段显示正常。
  捕获曾发现只设 height 导致宽度为零，已修复并保留真实布局回归。
- 生成物和日志位于 `target/scene-viewport-validation/2026-09-10/p3/`；fmt、242 份 Markdown、
  workspace 依赖和 diff 检查通过。电脑尚未回复解锁，未声称真实窗口 TRS 操作通过。


## 阶段 4

`ImageViewport` 增加 opt-in 详细 Hover/Begin/Update/End/Cancel 协议，坐标为视口局部逻辑像素。
旧 Action 与 4px slop 保留。Begin 即时捕获，End 包含最终坐标；非匹配释放不结束捕获，移出视口
只清空未按压 hover。宿主按整次按压仲裁 Gizmo 与相机，取消后保留指针阻断，下一帧键盘激活仍可用。

`SceneInteraction` 每文档独立，冻结 Project/Scene/Entity、项目/作者 Revision、真实相机、视口 Rect
与 DPR。拖动期间仅持有完整 TRS 草稿和临时 draw 矩阵，Inspector 暂时只读显示草稿。松开调用
阶段 3 的 prepared `SetTransform` 一次；零移动不产生历史。Esc、失焦、选择/文档/版本变化、Busy、
预览失败和布局/DPR 变化均在发布前取消未完成草稿，已经应用的事务不被回滚。

局部 X/Y/Z 箭头、XY/XZ/YZ 平面按相机投影绘制，手柄基准为 90 逻辑像素，命中范围宽于墨迹。
亮色模型上使用细暗边保持辨识度；悬停/拖动加亮并显示轴名，其他手柄在拖动时降低明度。
轴与射线求最近点、平面求交，父线性逆变换将世界增量映回作者局部坐标；非均匀/负父缩放不做
TRS 近似分解。近平行、近奇异、非有限输入明确拒绝。Prefab placement 根仍是可编辑作者实体，
不能凭 `prefab_source` 非空误判为只读展开节点。

render 接收一次 encode 的 draw identity 矩阵覆盖与有界 `GizmoMesh`。覆盖矩阵同时影响实例位置、
镜像绕序与透明排序；Gizmo 在场景之后绘制，Always 深度测试且不写深度。几何/纹理资源不重传；
当前 renderer 每次 encode 仍上传所有实例矩阵，不声称仅上传变化实例。子树变换保留 Prefab 与
Model 节点偏移，纯平移使用 f64 增量路径，避免大世界原点的逆矩阵相消。

### 验证记录

- `cargo test --locked -p cell_editor --lib -- --test-threads=4`：207 passed，3 ignored。
  新增数学 8 项、事务/取消/相机回归及键盘激活协议回归。最初默认高并发全包运行中，两个已有
  材质测试触发 5 秒任务等待时限；降低测试线程后的同一全包全部通过，没有修改该等待器。
- `cargo test --locked -p eui_components --lib --quiet`：208 passed；随后追加无按压 Leave 回归，
  `image_viewport` 聚焦 12 项全部通过。共享组件 wasm 检查通过。
- render 检查与 1 条 CPU mesh 验证、2 条真实 Metal GPU 回归通过：覆盖像素、失败原子性、资源
  不变、同 view encoder 顺序、镜像及透明排序。WebGPU 浏览器执行留到阶段 6。
- `cargo test --locked -p cell_editor --lib capture_scene_viewport_environment_gpu -- --ignored --nocapture`：
  实际应用离屏捕获 1 项通过，生成空场景、模型、临时拖动和取消恢复四幅完整 Workbench 图。
  最终模型/拖动图已检查，Gizmo 跟随对象，Inspector 显示草稿，作者 Revision 不变。
- 最后视觉描边调整后，数学 8 项和完整应用 GPU 捕获再次通过；Desktop scene-demo 构建、
  `cargo check --locked -p cell_editor --lib --target wasm32-unknown-unknown` 均通过。
- fmt、文档、依赖政策与 diff 检查通过。日志与四幅 PNG 在
  `target/scene-viewport-validation/2026-09-10/p4/`。
- 原生交互仍受环境限制：本阶段再次检查桌面返回
  `The Mac is locked and automatic unlock could not unlock it`；浏览器控制同时返回
  `codex app-server exited before returning initialize`。没有将离屏测试冒充窗口或浏览器手动验收。

## 阶段 5

四个变换按钮正式接入，每文档独立持有工具选择；当前工具以青蓝底/边框和 selected 语义标识。
切换工具取消未发布草稿；只读、无选择、忙碌、快照/预览失败统一禁用，右侧视图工具继续仅展示。
旋转轴环的绘制、命中与角度还原使用同一作者局部平面，后半环降低明度；角度连续跨越 ±180°，
以原始四元数右乘局部增量。单轴缩放和中心等比缩放采用连续正因子，保持原始符号、比例与合法
微小初始尺度。通用工具按中心方块、缩放端点、平移平面、平移轴、旋转环仲裁重叠命中。

Inspector 九个输入显示同一完整 TRS 草稿；提示行实际绑定角度/倍率/位置增量和取消方式。
预览与提交均按真实父变换计算，不近似分解非均匀父级。合法近单位四元数使用实际线性矩阵逆，
避免把转置误认为逆导致释放后跳变。大世界原点下，旋转/缩放从授权快照重组相对子树与 Model
局部偏移，避免放大绝对位置已经丢失的低位；纯平移继续使用 f64 增量路径。

### 验证记录

- `cargo test --locked -p cell_editor --lib -- --test-threads=4`：228 passed，3 ignored。
  包含 19 条 Gizmo 数学回归，以及真实工具按钮、每文档隔离、只读重开、工具切换取消、
  迟到/重复 End、一次 Undo 与实际提示 Label 的 13 条手势回归。
- 独立审计发现并修复了四元数容差的转置/逆偏差，以及预览错误时按钮仍启用的问题；
  另补大世界原点放大微小偏移的回归，临时矩阵与提交后直接重投影一致。
- 完整应用 Metal GPU 捕获 1 项通过，生成 10 幅空场景/模型/拖动/取消与三种新增工具图像。
  最终旋转和缩放拖动图已查看，选中工具、模型、手柄及 Inspector 角度/倍率提示一致。
- 最终 Desktop scene-demo 构建和 wasm32 应用检查通过。fmt、文档、依赖政策与 diff 检查通过。
- 日志和图像保存在 `target/scene-viewport-validation/2026-09-10/p5/`。
  浏览器实际运行与发布单列于阶段 6。

## 阶段 6

### 浏览器领域与 GPU

2026-09-10，Chrome `152.0.7977.76`，真实 WebGPU `BrowserWebGpu` 后端，Apple / metal-3，
`isFallbackAdapter=false`。使用与 Cargo.lock 匹配的临时 `wasm-bindgen-test-runner 0.2.128`，
未更换本机已有全局 runner。

- `scene_editor --test web_editing`：3 passed，0 failed，9.03 秒。覆盖导入、共享模型、
  多实例完整 TRS（旋转与负缩放）、Undo/Redo、保存后 ReadOnly 重开、旧 prepared 防覆盖和取消。
  保存与重开在同一浏览器上下文内执行，IndexedDB 实际读写；不是对原生存储测试的替代描述。
- `render --test static_scene_gpu` 的 `editor_` 过滤：3 passed，0 failed，8 filtered，1.70 秒。
  覆盖空场景环境/网格深度/顺序、临时覆盖恢复/失败原子性/同 view 顺序，以及镜像与透明排序。
- 两个 wasm 测试构建均使用 `--locked`，浏览器无 pageerror。完整命令与 JSON/PNG 证据在
  `target/scene-viewport-validation/2026-09-10/p6/`。

### 原生运行

阶段 5 验证后的 Desktop scene-demo 二进制已启动，通过正式 Provider 在独立临时工程生成并保存
`Main.scene`、Model、两个 Material 和 Prefab。进程采样确认进入 winit / EUI 布局与渲染循环。
锁屏期间没有取得实际窗口截图与人工手势验收；不将生成的工程或离屏捕获描述为窗口交互通过。

### Web 应用与发布

发布使用实际 `cell_editor` release wasm，启用已有 `scene-demo` 验收入口；工程保存在访问者的
浏览器 IndexedDB，不上传个人工程。普通根 URL 打开完整编辑器；`?cell-scene-demo=create`
每次启动创建一个独立示例工程，重开已保存工程时应移除参数。
新增可选只读 WebMCP `get_editor_startup_status` 仅报告与启动画面相同的就绪/错误状态，
不暴露工程内容，不模拟 Scene 编辑或持久提交；不支持该 API 的浏览器正常启动编辑器。

实际应用（非测试页）以最终 release wasm 在 Chrome 运行并完成：

- Hierarchy 选择对象，平移 X 临时预览与松手提交；旋转 X 到约 -35.5567°，预览与提交位置一致。
- 编辑菜单一次 Undo 恢复原角度，再 Redo 恢复旋转。确认异步命令与后续快照加载完成后再读取画面，
  不以立即截图误判事务结果。快速合成 Ctrl/Meta 按键未作为快捷键验收证据，Undo/Redo 使用真实菜单。
- 中心等比缩放到 `1.3864585836671233`，保存后刷新页面、从正式项目对话框重开工程和 Scene，
  旋转四元数 `[-0.3053355652747232, 0, 0, 0.9522448175644568]` 与三个缩放值保持一致。
  另一实例仍为原始位置、单位旋转和单位缩放。已直接读取该测试工程的 IndexedDB 保存字节核对。
- 通用工具中心缩放产生临时倍率，Esc 后恢复已保存状态；顶视图/右视图切换、1200×800 与
  1600×1000 视口调整正常，工具条保持锚定，标题命令在窄画布换行。导航前后 HEAD 完全一致。
- 修复实际浏览器捕获发现的长提示截断：数值反馈与“松开提交，Esc 取消”分行，平移只显示活动轴。
  修复后 19 条数学测试、旋转手势/真实 Label 回归、Desktop 构建和最终 release 构建均通过。
- 最终压缩版实际启动成功，`data-eui-ready=true`、BrowserWebGpu，页面无错误。当前 Chrome
  未提供 `document.modelContext`，可选只读 WebMCP 的真实注册/调用验证保留为未覆盖，不阻断发布。

公开静态托管有[单文件 25 MiB 限制](https://developers.cloudflare.com/workers/platform/limits/)。
Trunk 采用 Binaryen `-Oz`，再使用[传输适配脚本](../../scripts/prepare_cell_editor_sites.py)将完整 wasm
从 27,125,377 字节无损压缩到 11,997,687 字节。浏览器下载使用 SHA-384 校验，流式解压后交给原
wasm-bindgen 初始化，不改变 wasm 内容或另写简化编辑器。压缩往返、重复执行拒绝、未知 bootstrap
保持原文件、所有内联脚本语法与资源大小检查通过。浏览器已实测压缩文件加载；无需服务端解压。

### 公开交付

Sites 已返回生产部署成功，访问级别为 Public：

- [Cell Editor Web](https://cell-scene-editor.wangxing2025.chatgpt.site)
- [新建可操作的 Scene 示例](https://cell-scene-editor.wangxing2025.chatgpt.site/?cell-scene-demo=create)

新建的无登录 Chrome 上下文已从该公网地址实际启动示例工程，两个模型正常显示，
BrowserWebGpu 就绪且无 pageerror。线上再验证平移提交；以 150ms 按键节奏执行 Ctrl+Z / Ctrl+Y，
位置分别恢复与重做，快捷键操作通过。公开版本与已验证的本地静态目录使用同一源版本和传输文件；
上传归档仅含 8 个必要文件，已移除 macOS AppleDouble 元数据。Site 源码提交、保存版本与生产
部署的对应记录位于 `target/scene-viewport-validation/2026-09-10/p6/sites-publication.json`。
