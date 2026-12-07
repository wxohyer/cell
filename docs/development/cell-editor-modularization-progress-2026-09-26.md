# Cell Editor 模块化补全施工状态

起点 `main@8559525f`，本轮按[补全实施计划](cell-editor-modularization-implementation-plan-2026-09-26.md)
逐个可回退边界提交。外观以[本轮 P0 实跑截图](cell-editor-modularization-p0-2026-09-26.md)
为准；旧设计稿不覆盖当前 Workbench。以下“已提交”表示该子切片通过注明的验证，
**不表示 P1–P9 整阶段已完成**。这份记录对应 2026-09-26 的迁移，不是当前功能状态；当前边界见[模块说明](../architecture/module-boundaries.md)和[前端入口](../../frontend/README.md)。

## 已归并的分片记录

| 分片 | 当时验证范围 | 原始记录 |
| --- | --- | --- |
| P3 动态字段行 | 保留 WidgetId、焦点与光标；模板构建失败不改原树，卸载后旧命令失效。此片只证明基础机制。 | [P3](https://github.com/wxohyer/cell/blob/178e979e97aa16d751d0cb74b97fa5d7e04ca946/docs/development/cell-editor-modularization-p3-2026-09-26.md) |
| P4 Blueprint | 声明式工具栏与文档实例、层级投影，含 Metal 固定画面和 wasm 编译；不含真实 IME 与手势。 | [P4](https://github.com/wxohyer/cell/blob/178e979e97aa16d751d0cb74b97fa5d7e04ca946/docs/development/cell-editor-modularization-p4-blueprint-2026-09-26.md) |
| P5 UI | 声明式文档、组件树与拖放意图，含 Metal 固定画面和 wasm 编译；不含真实键盘与长尾时延。 | [P5](https://github.com/wxohyer/cell/blob/178e979e97aa16d751d0cb74b97fa5d7e04ca946/docs/development/cell-editor-modularization-p5-ui-2026-09-26.md) |
| 共用层级 | 三域共用展示树与输入意图，Host 仍负责会话、权限及命令。验证含共享前端、应用集成及依赖检查。 | [共用层级](https://github.com/wxohyer/cell/blob/178e979e97aa16d751d0cb74b97fa5d7e04ca946/docs/development/cell-editor-modularization-hierarchy-shared-2026-09-26.md) |

## 施工日志

| 计划范围 | 本轮已提交的具体能力 | 仍需完成 |
| --- | --- | --- |
| P0 | `f77b4f5d` 更新当前目录导航，捕获 Blueprint/UI/Scene 当前 Metal 基线及环境/LFS 检查 | 真实 Native/Web 和完整输入、保存、长尾基线 |
| P1 | `cf53be5b` 解析模板/实例主题与命令身份；`4228927e` Scene 主工具栏 XML；`4ca47b24` Scene 三层文档 XML；本次三个前端通过注册表贡献 Inspector XML/CSS | 注册工厂和 Inspector provider 的完整文档生命周期仍待完成；其它固定模块逐域接入 |
| P2 Scene | `a8a3cb89` 起固定工具层/显示设置 XML 与 Transform、材质、Mesh、层级、特效外壳归位；`062a9625` 类型化文档工厂；本次将 SceneUi 展示状态与 Draft 迁入 Scene 前端 | Host 仍有授权适配、特效动态行、完整模块注册与 Inspector provider，更多文档交互逻辑待归位 |
| P3 | `5bf3f884` 保留式 keyed 行增删/重排；`3b80c606` 起接入 Scene 材质动态行；Blueprint 已有稳定字段 schema 与生产 keyed 行 | UI 动态字段、其它 Scene 字段、真实 IME 与多选租约 |
| P4 Blueprint | `ca9166b3` 文档三层 XML/六按钮；`6837bf0e` 节点树投影；`b11d1985` 语义请求规划；`6cfcaf83`、`f8b1fae8` 字段 schema；本次全部 Inspector 字段行进入保留式 XML 模板 | 节点库/层级容器、Host 剩余行为归位与真实多文档验收 |
| P5 UI | `13c80aaa` 文档三层 XML；`9a94554b` UI 放置规划；`07c831bd` 组件树投影；`7a9e108c` 批量 Slot 与删除规划；`b76a0d86` 复制/层级命令规划；`cccdf257` 六按钮 XML；`2970b004`、`14811123` 父容器 Slot 核心 schema；本次 UI Inspector 全字段类型化投影 | 组件库、层级容器与父 Slot Inspector 生产模板、布局小控件和其余命令纵切 |
| 共用层级 | `69363714` 将共用 TreeView 输入/选择/重命名/拖放适配移至 `frontend/shared`，保留 app 装配别名 | app 中三域动作执行的余下分派逐域收口 |
| P8a 精确失效 | `096b8305` 起建立连续票据并保留无关 Scene/UI/Blueprint 视图；本次将单步反向 Undo 纳入票据，未激活视图延迟到切回时验证 | 复合/含依赖变化的 Undo、外改等精确失效仍待完成 |
| P6a 缩略图/预览策略 | `0de42d3a` 起将缩略图兴趣、内存策略与任务身份收成 `ThumbnailCoordinator`；`7b04874f` 将模型/高斯/预构件/特效预览需求归 `asset_preview`；本次接入材质及其可选模型需求 | Session 授权、任务调度、磁盘写与 Image 等其它预览读取策略仍待窄端口收口；实际 GPU 工作留 Host |
| P6b | `82e05129` 同一共享缓存去重 Scene/模型预览的已验证高斯解码 | 中立资源图读取、原始来源读取去重与多场景压力 |
| P7b | `83cfa01f` 热磁盘缩略图查找绕过生成空闲门槛，冷缺失仍延迟生成 | Web CPU Worker、派生缓存格式/LRU/退避及真实热命中耗时 |
| P8b–P9 | 本轮以测试 feature 验证实际 Blueprint/UI/Scene Adapter 的内存接受→保存→重开协议 | 三编辑器生产 GUI 接入、保存期间编辑、恢复/Worker 与真实 Native/Web、资源压力总验收 |

本轮新代码的定向回归覆盖三个前端、应用 Scene 49 项、Blueprint 16 项、UI
层级 6 项、文档 Tab/分屏 14 项，及各切片的 wasm 检查；Scene、Blueprint、UI
文档区域已做当前 Metal 截图对照。Scene 固定工具区、Blueprint 编辑视口与 UI
文档视口的对应画面均为零像素差。展开的 Scene 显示设置有当前实跑截图，
P0 没有其展开态旧图，因此仅记录可视检查。

当前提交的整包库集成测试 `cargo test --locked -p cell_editor --lib --quiet`
为 262 项通过、20 项显式忽略、零失败；[原始日志](evidence/cell-editor-modularization-progress-2026-09-26/cell-editor-lib.txt)
可复核。它不替代最终 workspace/all-targets、真实浏览器与原生窗口验收。

后续 P2 子切片把特效绑定弹窗的固定结构声明在 Scene 前端；组件/资源选择、
数字草稿、锚点和 Clip 行仍由现有代码按授权快照生成。本次重新运行
`cargo test --locked -p cell_editor --lib --quiet`：262 项通过、20 项忽略；
`cargo check --locked -p cell_editor --target wasm32-unknown-unknown` 通过，
`effect_bindings` 的五项定向测试通过（含草稿取消、一次事务与保存重开）。
主题切换时保留弹窗按钮身份。真实 macOS/Web 视觉和交互仍未在本子切片复验。

后续 P5 子切片增加无窗口的 `UiAuthorCommandPlan`，Host 仍持有唯一 Session、
修订和事务入口。本次 `ui_editor` 57 项测试通过；`cell_editor` 的 UI 作者
布局、结构、只读/忙碌及剪贴板保存重开定向回归通过，wasm 检查通过。
此子切片不改变 UI 面板外观，其它 UI 命令规划与 Inspector 结构仍待迁移。

后续 P5 子切片将 UI 工具栏拆成六个 XML 声明的独立控件，按下即执行、
450/419/240/150 宽度和辅助功能激活经前端测试验证；真实应用遮挡和分屏
回归通过。首次 Metal 捕获的 `ui-current` 与 `ui-inspector-current` 对照 P0
均为全图零差异像素；旧 Toolbar 叶已删除。清理后的 `cell_editor` 整包
测试 267 项通过、20 项忽略，wasm 和 Metal GPU validation 通过，
两张 UI 图再次全图零差异像素。真实 Native/Web 指针与 IME 仍待 P9 验证。
工具栏布局和单个按钮的渲染/输入随后归到 UI 前端的 `author_toolbar`
模块，作者画布只保留共用的视图状态及动作语义；不是把第二套整块工具栏
留在 `author_view.rs`。
后续 P5 子切片将复制、重排、重设父级的目标与语义参数下沉到同一无窗口
规划器。`ui_editor` 规划测试和 `cell_editor` UI 作者结构、层级真实指针、
剪贴板保存重开回归通过，wasm 检查通过；仍未替代原生/Web 手工验收。

后续 P4 子切片将 app 中的 Blueprint `match BlueprintEditKind` 参数构造
下沉到 `blueprint_editor::author_commands`，前端只重导同一类型化意图。
无窗口规划测试和应用 Blueprint 作者控制器 14 项通过；完整节点交互、
保存重开、Native/Web 与长尾性能在本切片提交前继续复验。
`blueprint_editor` 核心及集成测试通过（库 28 项、其它测试组均通过），
`blueprint_editor_frontend` 134 项通过/1 项忽略，应用 Blueprint 16 项通过，
wasm 和 Metal GPU validation 通过。两次同夹具 Blueprint P0 对比均仅在
视口 `(605,146)` 有 1 个像素差异，UI 与其它区域一致；未把这解释为性能
或真实窗口输入验收。

后续 P3 子切片开始在实际 Scene Inspector 使用 keyed 动态行：同材质槽跨作者
Revision/主题切换保留 Label WidgetId，切槽和实体时卸载旧行。编辑用 Select、
pin 及原 MaterialDecision/Project Command 路径不变。此切片只覆盖只读摘要行，
不能据此宣称动态可编辑 Inspector 已完成。`cell_editor` 整包库测试 263 项通过、
20 项忽略；wasm 检查、Scene Metal GPU validation 通过。Metal 截图
`/tmp/cell-scene-viewport-model.ppm` 与 P0 `scene-current.png` 的 Inspector 区域
`(1200,0)-(1600,1000)` 为零差异像素；全图仅底部状态文字时间区域有差异。
后续 P3 子切片让材质 Select/pin 随完整目标创建和卸载；跨同一 Scene 的
目标切换会把键盘焦点交给新控件，旧指针释放仍不能写到新目标。
本次 `scene_editor_frontend` 材质测试 5 项、`cell_editor` 材质集成测试 8 项、
整包库测试 263 项通过/20 项忽略，wasm 检查和 Scene Metal GPU validation
通过。新截图的 Inspector 区域与 P0 `scene-current.png` 仍为零差异像素；
真实窗口与浏览器交互尚未完成 P9 验收。

P8a 的首个严格纵切不在 Blueprint 回显热路径查询 Catalog：局部属性回执只追加
一个有界 Diff 票据。返回已缓存的 Scene 时才核对每一段 Revision 连续、当前
Catalog 的反向依赖闭包及资源版本；只对 FULL 且无读取中的 Scene 衔接项目
Revision，任何未知变化都走原读取路径。无窗口跨域回归验证切回无 Scene
重读、原 Blob Arc 继续复用，且随后的 Scene 编辑能按新项目基线提交。
这个 Blueprint 属性纵切本身不覆盖 UI 投影。
后续 P8a 子切片移除通用 `execute()` 派发前的全域失效：命令未成功不会让
Scene/UI 重读；成功、冲突或发现保留快照确已过期时仍失效。读取中的回执
继续由项目修订与 Scene generation 核对，不能把旧画面当写入基线。
真实 ProjectSession 的无效目录/有效目录回归验证失败零重读、成功正常刷新；
Scene 读取取消、UI 字体局部回执和项目健康状态回归通过。`cell_editor`
整包库测试 266 项通过、20 项忽略；原生窗口/Web 输入和 P95/P99 仍待 P9。

再下一 P8a 子切片使已完成的 SceneLoadPlan 与快照同时衔接：除原有
Diff/依赖/资源 Head 校验，还比较计划持有的 Catalog 依赖和每个资源描述版本，
仅更新项目修订而不重读模型。跨域回归从常用 UNLIT Scene 切回，并在此后
升至 FULL，验证仍沿原计划扩展需求、保留已载入 Blob 与 Scene 写入基线。

随后 P8a 子切片为已打开 UI 文档复用同一 Blueprint Diff 票据：切回时只在
Project/Catalog/依赖闭包均一致且无 UI 读取中的条件下衔接项目修订，保持
作者文档 Revision 和现有视图 generation；不触发 `set_document` 重建。
无窗口回归还验证衔接后的 UI 创建命令在新的项目基线下成功。
本次 `cell_editor` 整包库测试 267 项通过、20 项忽略，wasm 检查通过；
UI 分屏切换、字体局部回执与新跨域回归均通过。真实 Native/Web 操作及
输入到可见帧长尾仍在 P9 门禁中。

后续 P8a 子切片把隔离作者 Diff 票据提升到 Host 的公共投影协议；单 Scene
作者修改后切回无依赖的 Blueprint，复核 Catalog 后保留原图对象与作者文档
Revision，只衔接项目基线。无窗口回归检查原图 `Arc` 身份、零新作者读取，
以及后续 Blueprint 属性命令仍能提交；读错/依赖不明仍回退原刷新。
本次 `cell_editor` 整包库测试 268 项通过、20 项忽略；一次旧断言因票据
从 Blueprint 专用扩为三域共用而失败，改为核对精确 Revision 区间和资产后
定向及整包重跑均通过。Native/Web 输入、恢复与长尾性能尚未由该测试证明。

P6a 首切片把缩略图兴趣状态和纯 Catalog 投影移出 Host。前端兴趣 2 项、
应用缩略图 11 项、模型预览读取优先级与实际 Browser ToolView 兴趣回归
通过，wasm 编译通过；任务排空、资源授权与 GPU 提交仍由 Host 执行。

P6a 下一切片由 `asset_preview::thumbnail_policy` 承接内存缓存与失败状态：
取消回执不消耗重试，Busy/RevisionConflict 有界，浮动依赖 Head 改变只清
相关缩略图。`asset_preview` 76 项通过/5 项忽略，应用缩略图 11 项、
模型读取优先级和 Browser 兴趣测试及 wasm 检查通过；真实磁盘热命中、
GPU 多消费者压力与 Web 长任务仍需后续阶段验证。

P6a 再下一切片把可丢弃的缩略图读取/GPU 身份协调放进
`asset_preview::thumbnail_jobs`，项目 reset 只清显示候选，不提前释放在途门禁。
前端 78 项通过/5 项忽略、应用缩略图 11 项、模型读取优先级和 Browser
兴趣回归及 wasm 检查通过；真正的 ProjectSession、TaskHost、GPU 与存储
回执仍归 Host。

P6a 后续把缩略图兴趣、内存缓存和任务身份组合为单一可丢弃协调器，避免
Host 重复维护可见项、重试与在途 key。`asset_preview` 79 项通过/5 项忽略，
应用缩略图 10 项、模型读取优先级和 Browser 兴趣回归及 wasm 检查通过；
Host 仍在派发前与回执后复核 ProjectSession 身份。

P6a 模型预览策略子切片把 wanted、精确项目/版本/代数、已显示数据、错误和
有界 Busy 退避收进 `asset_preview::model_request`。取消在途读取、单任务排空、
Session 授权与 GPU 仍归 Host；项目/模型切换后的迟到结果由前端策略拒绝。
`PreviewReadError` 也归到 Preview 共用层供模型与材质读取使用。模型预览
定向 15 项通过/2 项忽略、材质预览 7 项通过；原 Host 的重复 Busy 上限
测试已由前端状态测试替代。`asset_preview` 全包 80 项通过/5 项忽略，
`cell_editor` 整包库 271 项通过/20 项忽略，wasm、依赖和文档检查通过。
其它 Preview 读取策略仍待迁出。
P6a 后续子切片将材质球及可选自定义预览模型的需求身份、代数、已显示数据和错误
也归到 `asset_preview::material_request`；切换模型或项目后旧回执不能覆盖当前
预览。材质定向 7 项、模型定向 15 项通过/2 项忽略；Host 仍持有授权、读取
任务与资源缓存，Image 等其它 Preview 策略尚未归位。`asset_preview`
全包 81 项通过/5 项忽略，`cell_editor` 整包库 271 项通过/20 项忽略；
wasm、依赖及文档检查通过。

P7b 首个调度切片把已授权的派生缓存查找从 300ms 空闲门槛前移：可见资源有
磁盘命中时直接安装缩略图；缺失时只记录精确来源身份，模型依赖读取和 GPU
生成仍等待原空闲门槛。项目/修订/可见范围变化清除或裁剪查找记录；缓存回执
仍经 Session 与 Catalog 复核。新增有真实项目与隔离缓存目录的命中、未命中
回归。此切片尚未实现 Web CPU Worker、压缩格式、磁盘 LRU 和端到端热命中
耗时门禁，因此不能关闭 P7 阶段。`asset_preview` 79 项通过/5 项忽略，
应用缩略图 17 项与整包库 269 项通过/20 项忽略，wasm 编译通过。整包回归
发生在前冷后热筛选修正前；修正后的缩略图定向 17 项及 wasm 已重新通过。

P6b 首个高斯资源复用切片让 Scene 与模型预览使用同一 `ResourceCache` 的已验证
解码结果。键同时包含内容摘要和 `.splat`/PLY/KSplat 格式；调用方分别通过自己的
ProjectSession/Catalog 读取和来源证明后才能复用，缓存命中不代替授权。
高斯 `Arc` 的驻留字节按实际 Vec capacity 计费；原生测试验证两个不同资产、
同一内容只解码一次并复用同一 Cloud；另有场景拖入高斯并切到模型预览的
真实 ProjectSession 回归，验证两种消费者复用同一 Cloud。通用资源图读取
仍在 Scene loader，原始来源读取尚未去重，Web Worker/GPU 压力及多场景
文档复用仍待验收。本切片资源/Scene/预览相关 crate 全测试、应用整包库
269 项通过/20 项忽略，新增跨模块定向测试与 wasm 编译通过。

P8a 后续切片允许权威 Diff 中同一资产的作者版本单步回退，覆盖一次 Undo 的
`Semantic + WorkingCopyChanged` 回执；仍拒绝跨资产、复合、版本跳跃或缺身份的
变化。通用命令完成时仅保守刷新当前激活的 Scene/UI 域，未激活视图保留到
切回，再对连续票据、Catalog、依赖闭包和原资源版本做原有核对。真实
ProjectSession 回归覆盖 Blueprint 改名后 Undo 与 Scene 的完整 UNLIT→FULL
计划复用、UI 作者视图复用，以及 Scene 实体创建后 Undo 与 Blueprint/UI
回切；回切后仍能提交新编辑。复合 Undo、资源依赖更改和外部修改继续安全
回退全量刷新，本切片不宣称它们已精确化。`cell_project` 库 125 项、
`cell_editor` 整包库 272 项通过/20 项忽略；追加的撤销后作者回显断言
定向复验通过，wasm 编译和文档检查通过。真实 Native/Web 操作、长尾帧
以及多消费者压力仍待 P9。

P8b 跨层协议切片新增 `cell_editor` 的 `memory-authoring-test` feature，
在真实 Host 注册的 Blueprint/UI/Scene Adapter 上执行 `AcceptedInSession`，
核对正式 Head 不变、会话作者内容已更新，再显式 Save All、关闭并重开验证
Blueprint 标题、UI 根名称与父 Slot、Scene 实体名称。UI 连续两次内存编辑
合成一次 Save All。
该定向测试通过，默认产品路径未切换；[内存优先施工记录](editor-memory-first-implementation.md)
列出 D3/D4 仍缺的 GUI 投影、UI/Scene、保存冻结并行编辑、Web Worker 与恢复门禁。

P5 的 Slot schema 首切片将原 `author_view` 中的宽高、四边距、范围、Anchor
点/拉伸、Overlay/Linear/Grid/Dock 对齐和 Dock 区域参数投影迁入
`ui_editor::slot_inspector`。随后单字段解析也归到同一核心入口，现有前端
只把过渡期的中文点击行映射到稳定 key；每项有编辑器类型，多选比较按 key
而非中文标题。展示/解析同值回环在各类 Slot 中验证；真正的提交、Draft 和
当前 UI 不变。
`ui_editor` 59 项、`ui_editor_frontend` 63 项通过/1 项忽略，应用 UI 作者
定向 9 项和 wasm 编译通过。两张 UI Metal 截图与 P0 全图零差异；生产
`UiAuthorInspector` 仍是自绘叶，声明式 Slot 行与 UMG 风格小控件尚未完成。

P5 后续在 UI 前端建立完整的类型化 Inspector 展示投影：节点基本字段、父容器、
容器属性、多选混合值、父 Slot、锚点预设和单位工具都有稳定 key/编辑器种类。
现有自绘 Inspector 消费同一投影的标题与值；辅助功能字段身份包含文档根、
选择集合和字段 key，普通作者 Revision 不再重分配字段身份，切目标仍失效。
根无 incoming Slot、多选按 key 比较及辅助功能回归通过。这仍是 P5 声明式
生产行之前的 schema 切片，外观、提交和草稿路径未改变。
`ui_editor_frontend` 66 项通过/1 项忽略，应用 UI 作者 9 项、wasm 编译
及 Metal GPU validation 通过；两张 UI P0 截图全图零差异像素。

后续 P2 子切片把 Scene 文档的快照安装、片段按钮文案和可编辑工具租约投影
从 `editor_documents` 迁入 Scene 前端的只读 `SceneViewFrame` 同步函数。
`scene_editor_frontend` 31 项通过/1 项忽略，应用 Scene 50 项、Tab 14 项通过，
wasm 和 Metal GPU validation 通过；P0 当前 Scene 截图的 Inspector 与工具栏
区域均为零差异像素。真实窗口操作仍待完成。

后续 P2 子切片将 Scene 的单文档模板、预览、快照和命令身份收进
`SceneDocumentView` 类型化工厂，Host 只构造实例并保留 Tab/Session；
项目切换、资产失效和关页均调用视图 Draft 取消，已派发作者命令仍由 Host
排空回执。Scene 前端文档测试、应用 Scene 50 项、Tab 14 项及动画时钟
3 项通过，wasm 与 Metal GPU validation 通过；P0 Inspector/工具栏区域仍
是零差异像素。完整模块注册与 Inspector provider 还没有关闭 P1/P2 门禁。

P2 后续把原 `app/scene_ui.rs` 中的 Inspector 控件状态、Transform Draft、
材质槽显示/选项缓存与手势生命周期移到 `frontend/scene::scene_ui`。
App 只汇集已授权 `SceneUiFrame`，在提交前核对当前对象与作者版本，再调用
唯一 Project Command；材质选项仍按前端缓存需要懒查询。Scene 前端 32 项
通过/1 项忽略，应用 Scene 50 项、文档 Tab 14 项和 wasm 通过。
Metal Scene Inspector 与工具栏对 P0 都是零像素差，GPU validation 通过。
`cell_editor` 整包库 271 项通过/20 项忽略，依赖及文档检查通过。
完整模块注册、特效动态行与 Host 其它跨域路由仍待后续阶段。

P1 静态贡献子切片将 Blueprint/UI/Scene Inspector 模板与样式挂到各自的
`EditorModuleRegistration`，`cell_editor` 只将注册列表组合进 Workbench，
删除对三个前端常量的逐个替换。注册回归检查三种 Tab key 恰好各一份；
真实 Metal 夹具中两张 UI 图与 P0 全图零差异，Blueprint Inspector 与
上一已提交声明式截图全图零差异。模板贡献还不等于完整的注册文档工厂、
activate/deactivate 与 Inspector provider 生命周期，P1 继续保持进行中。

后续 P4 子切片将 Blueprint Inspector 的字段类型、节点族字段投影和输入值到
领域意图的解析从绘制控件迁入 `blueprint_editor::inspector_schema`。布尔值仍投影为
复选框语义并产生一笔属性命令，Format Text 参数数量仍限制为 1–8 的整数。
前端保留字段租约、焦点、输入缓冲和现有绘制；生产 XML 仍只有
`BlueprintInspector` 叶节点，所以这一步仅建立领域 schema 边界，**不算**
完成声明式 Inspector。后续须按节点族建立 keyed 字段模板，并把真实绘制、命中、
提交与回执作为一个纵切迁出 Canvas，不能并存两条编辑路径。
本切片 `blueprint_editor` 30 项、前端 134 项通过/1 项忽略，应用 Blueprint
筛选 36 项通过/7 项忽略，wasm 编译和文档检查通过；尚未复验视觉与真实指针。
下一 P4 子切片把字段投影定为带稳定 key、编辑器种类与显示值的 `FieldSpec`，
所有节点族校验同一节点内无重复 key。现有 Inspector 与待提交状态判断都使用
同一投影；后续 keyed XML 行的身份不再依赖中文标签或 Revision。这仍是准备
界面纵切的类型边界，尚未将字段行声明进生产 XML。`blueprint_editor`
31 项、前端 134 项通过/1 项忽略、应用 Blueprint 筛选 36 项通过/7 项忽略，
wasm 编译通过。

后续 P4/P3 纵切将 Blueprint Inspector 的全部实际字段行声明为 TextInput、
Checkbox、Select 模板，由 `KeyedFieldRows` 按项目/资源/节点/稳定字段/编辑器类型
保留实例。旧 Inspector 手绘字段及点击分派已经删除；画布节点内联编辑继续用
原控件，并与 Inspector 共用同一作者意图队列。文本 Draft 首次变化冻结
`BlueprintEditContext`，普通作者 Revision 不回灌活动输入，迟到提交不能借新
Revision 覆盖他人修改；失焦确认是 EUI `TextInput` 的可选行为，未确认 IME
预编辑不提交。前端回归覆盖真实复选框指针、文本输入/Enter、颜色选择、
布尔 Pin 值、验证错误、Revision 变化和主题切换。Metal 截图见
[当前 Blueprint Inspector](evidence/cell-editor-modularization-progress-2026-09-26/blueprint-inspector-declarative.png)：
较 P0 全图只有字段控件区域 7164 像素差异，图视口仍只有先前同夹具的
1 像素差异；两张 UI 编辑器 P0 截图全图零差异。这是控件替代手绘后的
实际外观差异，不应报告成像素完全一致。真实 macOS/Web 指针、IME 与
性能长尾仍待 P9。EUI 库 536 项通过/1 项忽略、Blueprint 前端 142 项
通过/1 项忽略、`cell_editor` 整包库 271 项通过/20 项忽略；随后去除旧
Inspector 重命名回退，限定字段提交必须匹配已交付的作者快照；应用 Blueprint
筛选 37 项通过/7 项忽略，定向内联重命名与 Inspector 保存重开均通过。wasm
编译和 Metal GPU validation 通过。

当前 `app/cell_editor/src` 按 `rg --files -g '*.rs'` 为 72 个 Rust 文件、
约 48,323 行（含大量集成测试），
起点为 72 个文件、约 50,057 行。迁出共用层级测试也影响行数；真正的退出门禁
是 app 只保留 Session/Workbench/平台 Host/路由，新增字段或工具无需在 app
加入领域行为，功能、性能及资源复用有证据。当前 Blueprint Inspector 的
字段行已在生产 XML 中声明，UI Inspector 的全部字段现也有声明式控件；三个编辑
界面的层级/组件库及模块生命周期也未全部归位，故不得宣称整体完成。

本轮未重新验证真实 macOS 窗口、Web 页面、IME/触控板、保存期间编辑、崩溃恢复、
多文档资源压力或输入到可见帧的 P95/P99。P9 完成并提供这些证据后，再交用户
进行最终手工验收。

P5 的 UI Inspector 纵切在隔离分支 `codex/ui-inspector-declarative` 实施：
原专用叶保留背景和标题以维持当前 Workbench 外观，全部实际字段改由
`frontend/ui/ui/inspector*.eui.xml` 的 TextInput、Checkbox、Select、
AlignmentStrip、AnchorPresetPicker 和只读行组成。动态行身份含项目、资源、
目标集合、稳定字段 key 与控件类型；普通值/Revision 更新不重建控件。
文本输入首次变化冻结作者 Revision，焦点中的文字、光标与 IME 候选不会因
快照投影被覆盖。父 Slot 解析仍在 `editor/ui`，Host 继续执行唯一 Project
Command。已删除旧 Inspector 手绘字段及其输入处理，旧测试改为对生产控件
路径的回归。新增应用层真实 UI Inspector 改名→一次作者 Revision→保存→
关闭重开测试。定向前端 63 项通过/1 项忽略、EUI 组件 241 项通过、
`cell_editor` 整包库 273 项通过/20 项忽略，wasm 编译、文档/依赖检查和
Metal GPU validation 通过。Metal 对照 P0 同夹具：Inspector 区
`(1316,35)-(1600,712)` 有 82,906 个像素变化，Inspector 外部 0 个像素变化；
[当前控件画面](evidence/cell-editor-modularization-progress-2026-09-26/ui-inspector-declarative.png)
记录了预期的输入框/选择器外观增量。真实窗口指针、Web、IME 与长尾性能
仍待 P9，不能以测试与截图代替用户验收。

P7b 的缩略图写回补丁为已授权的 GPU 结果增加 32 项有界、按完整派生
缓存身份去重的待写队列。第一张图的磁盘写尚未完成时，第二张图仍可读取、
生成并排队写入；旧项目的在途写入仍须消费回执，项目切换清除未派发写入，
不会把旧图安装到新项目。写失败仅记录诊断，不撤销可见缩略图或修改
ProjectSession 作者状态。新增隔离缓存目录回归验证连续两项结果都能成为
后续读取的热命中；无缓存目录的失败仍保留画面。`asset_preview` 库 84 项
通过/5 项忽略，应用缩略图定向 14 项及整包库 275 项通过/20 项忽略，
wasm 编译通过。磁盘 LRU、
压缩格式、配额/故障下的真实浏览器调度与热命中时间尚待 P7b/P9 门禁。

P8b 的第一个 GUI 纵切在 `memory-authoring-test` 下使 Blueprint 标量字段
经过项目会话内存接受、授权作者映像回显、Undo/Redo、显式 Save All 与保存
重开。GUI Inspector 标题测试及 Controller 冲突测试验证正式 Head 在编辑
期间不前进、过期 EditCursor 不覆盖先前已接受的修改。默认产品仍保持现行
耐久路径；Scene GUI、保存冻结并行编辑、恢复调度和 Web Worker
尚未接通，本切片不关闭 P8b。`memory-authoring-test` 整包库 281 项通过/
20 项忽略，Web target 编译、文档与依赖检查通过；未做真实窗口或性能门禁。

P8b 的 UI 测试纵切将 UI Inspector 字段、父 Slot、Undo/Redo、复制选择与
显式 Save All 连到同一 `AcceptedInSession` 回执和 EditCursor。无窗口
Controller 回归覆盖先编辑 Blueprint、切到 UI 再编辑，最后一次 Save All
同时发布两域并分别重开。默认 UI 仍用耐久路径；Scene GUI、保存并行编辑、
恢复与真实 Web 验收未完成，这项提交只降低 D3 风险。
`memory-authoring-test` 整包库 285 项通过/20 项忽略，默认构建及 feature 的
wasm 目标编译、文档/依赖检查通过；真实窗口、保存中继续编辑和长尾延迟未验证。

P8b 的 Scene 标量纵切把实体名称、局部坐标和 TRS 的 Project Command 规划
抽到 `editor/scene` 的共用纯入口；会话确认后重算静态投影并沿用已有 CPU
模型块。真实模型场景回归验证 scalar 编辑及切到另一个 Scene 再返回时，
作者名称和块 `Arc` 均保留。三个编辑器顺序接受修改、一次 Save All 并分别
重开的回归也通过。默认路径未切；Scene 的结构/资源编辑、跨域 Undo 投影、
保存并行编辑、恢复及 Web Worker 仍待 P8b，不能交最终验收。
本切片 `scene_editor` 全包、应用默认 Scene 50 项、`memory-authoring-test`
整包库 290 项通过/20 项忽略，feature wasm 编译与 Metal Scene GPU validation
通过。真实 Native/Web 指针输入和长尾性能未由这些测试证明。

随后将十二个内存会话专项回归从 `project_controller.rs` 移到独立测试模块，
不改变产品代码和测试断言；主控制器文件由约 9000 行降到约 7600 行。
这只是测试组织清理，Host 的会话/资源职责仍需继续拆分。

P1/P4/P5 的侧栏结构切片把 Scene/UI/Blueprint 层级入口及 UI、Blueprint
库入口的生产 XML 移入对应前端，由模块注册装配进 Workbench 的既有停靠页。
域前端现在能直接定位这些入口结构；复杂树和卡片仍保留专用 Widget。
三域页面键、控件 ID 与停靠生命周期未变。相同夹具的 Blueprint/UI/已选
UI Inspector Metal 截图与切片前 PPM 逐字节一致，空 Scene 截图也逐字节
一致；GPU validation 通过。此切片不代表层级、搜索与卡片内容已全部
声明式化，后续 P4/P5 仍要处理内部结构。

P8b 的并行保存审查已将[冻结与重基合同](../architecture/editor-session-save-concurrency.md)
落文档：现行 Save 持锁，直接解除会抹掉 S+1 编辑及其 Undo/恢复；阶段实施
先限定可精确重基的工作副本命令，再扩到其它操作。文档不代表该能力已经编码。

P8b 测试模式的恢复刷盘现由独立 `ProjectTaskHost` 执行：已接受编辑仍由
唯一 Session 记录，恢复任务只冻结并同步连续序号前缀。真实 Blueprint 工程
验证 250 ms 后产生匹配 EditSession/EditSeq 的恢复候选；项目切换时旧会话
任务排空且不改新项目，作者命令门禁不被恢复任务占用。此切片未接自动
Save All、恢复选择界面、保存中 S+1 重基与 Web CPU Worker。
`cell_project` 调度器 5 项、`memory-authoring-test` 应用整包库 293 项通过/
20 项忽略，feature wasm 编译、文档/依赖检查通过。真实强杀与 Web 浏览器
恢复仍待验收。

P8a 的已证实作者 Diff 桥现在允许无资源关系变化的独立 Scene/UI 作者编辑
与 Blueprint 编辑一样衔接其它 Scene 的项目基线；Catalog 身份、完整反向
依赖闭包、资源版本和完整 SceneLoadPlan 仍须逐项通过。双 Scene 真项目回归
验证编辑第二个 Scene 后，回到首 Scene 保留模型块 `Arc`，原 UNLIT 计划
还能扩展到 FULL 而不重建载入的资源。带依赖/复合/外改仍保守刷新。

P2 的特效绑定对话框及其动态草稿/校验/展示整体归到 Scene 前端，App 仅通过
`EffectBindingHost` 提供已授权快照、特效预览读请求和一次 Project Command
提交。五项应用特效绑定回归保持通过；固定外壳 XML 未变，动态锚点/Clip
行仍是保留式控件，P3 的 keyed 声明模板仍待补齐。

P3 的下一切片把特效绑定的组件/资源选择、启用、种子、相位、强度和 RGBA
四通道普通字段声明到 Scene 前端 XML；无特效草稿时只挂选择表单，真实
锚点/Clip 动态行仍由原保留式 Draft 构造。打开真实特效弹窗做 Metal
GPU 捕获，与迁移前相同夹具比较，弹窗区域 `(490,175)-(1110,825)` 为
**零差异像素**；[当前实跑画面](evidence/cell-editor-modularization-progress-2026-09-26/effect-binding-declarative.png)
记录该控件状态，弹窗外少量项目资源名差异不视为界面改动。主题切换保留
活动 TextInput 身份，草稿取消和一次命令提交回归通过。P3 动态行和
IME/真实窗口输入仍需后续验收。

P3 再将动态锚点偏移及 Clip 起止 ticks 的数字行改为预解析 XML 模板，
主题事务同时包含这些动态模板。相同真实特效夹具的顶部与滚动后 Metal
弹窗区域都与迁移前**零差异像素**；
[滚动后画面](evidence/cell-editor-modularization-progress-2026-09-26/effect-binding-scrolled-declarative.png)
展示锚点区域。锚点目标/时间源 Select 仍在保留式代码中创建，跨重建
的稳定 key 与 IME 租约还未接入，P3 未结束。

P3 后续将锚点目标与时间源 Select 行也改为 Scene 前端预解析 XML 模板，
并纳入同一主题事务。真实特效夹具的顶部与滚动后 Metal 弹窗区域
`(490,175)-(1110,825)` 相对迁移前均为零差异像素；
`scene_editor_frontend` 32 项通过/1 项忽略，应用特效绑定 5 项通过/1 项
忽略，`cell_editor` wasm 编译通过。这个切片只迁移行结构，重建期间的
稳定 key、活动 TextInput/IME 租约和真实窗口输入仍需后续处理。

P3 动态行保留切片让锚点、时间源、偏移、Clip 与说明行都进入同一个
`KeyedFieldRows` 容器。时间源切换只增删 Clip 行，未变的锚点与固定字段控件
继续保留；字段 key 由打开的弹窗、Scene 实体、稳定字段标识及模板类型组成，
不含作者 Revision。旧动态控件的动作映射在重排后重建，控件的主题元数据
由行容器维护。当前场景时钟的真实弹窗回归验证固定字段与锚点控件 ID
保持不变，且不产生作品命令；同夹具 Metal 顶部与滚动后弹窗区域再次与
迁移前零差异像素。资源/组件切换仍建立新 Draft 并重建表单；真实窗口 IME、
Animator Clip 增删、跨项目迟到动作和长尾成本还需 P9 联验。
`editor_ui_shared` 19 项、`eui` 536 项通过/1 项忽略、`cell_editor`
整包库 278 项通过/21 项忽略，wasm、依赖和文档检查通过。

P9 的首个真实 Web 运行检查在 `http://127.0.0.1:8080/` 发现首帧前
`std::time` 的 `time not implemented on this platform` panic；先前的 wasm
编译通过并没有覆盖该调用。生产路径中的模型预览退避时钟、Blueprint
点击/拖拽时钟和 Host 场景重试时钟改用已有 workspace 的 `web-time`，
不改变计时阈值或回执协议。重新构建后，在独立浏览器会话中启动 WebGPU
Workbench、创建 Web 项目、打开蓝图、刷新页面、从浏览器项目列表重新打开
工程并确认原蓝图仍在；这些步骤控制台均为零错误。见
[蓝图工作区画面](evidence/cell-editor-modularization-progress-2026-09-26/web-blueprint-after-clock-fix.png)
与[重开项目画面](evidence/cell-editor-modularization-progress-2026-09-26/web-project-reopened-after-clock-fix.png)。
`asset_preview` 模型请求 1 项、Blueprint 即时拖动 4 项、应用模型预览
15 项通过/2 项忽略，原生与 wasm 编译通过。此检查只覆盖浏览器启动、
项目创建/重开和蓝图打开；未覆盖三域全部编辑操作与 P95/P99。

P6a 的磁盘缩略图探测身份归到 `asset_preview::ThumbnailCoordinator`：
同一可见版本的缺失只探测一次，待空闲再生成；版本或项目作用域改变会丢弃
旧探测身份，迟到旧回执不能标记新来源。Host 仍负责 ProjectSession 授权、
存储读取与后台任务。前端 2 项探测/重置测试、应用缩略图 14 项及 wasm
编译通过；磁盘 LRU、故障计数与 Web CPU Worker 仍属后续门禁。

P6a 图片预览策略切片把可见/置顶兴趣、128 MiB CPU 像素预算、隐藏图片
完整预览降级、版本失效和临时读取重试从 Host 收到 `asset_preview::image_request`。
Host 保留 Catalog/Blob 授权读取、取消、后台任务及完成时的项目/版本复核；
切项目和后到回执不再依赖 Host 维护第二套展示缓存规则。前端测试覆盖去重
与上限、完整预览降级、版本更换、重试上限与成功清理；应用图片队列 9 项
及原生/wasm 编译通过。真实 Web 大图片、跨场景内存压力和解码 Worker 仍待验收。

P8a 的多资产作者 Diff 纵切只接受一个 ProjectRevision 步长内、每个资产
恰好一个完整 Semantic 作者版本边及一个 WorkingCopyChanged、且没有
Catalog/依赖/其它变化的回执。Host 票据改为完整变化资产集合；未激活的
Scene/UI/Blueprint 回切仍要重新核对 Catalog、反向依赖闭包和资源版本，
未知变化继续走原刷新路径。分类器验证正向与单步反向、多资产、缺项、
重复项、版本跳跃及依赖变化；Host 测试验证多资产票据的集合和拒绝
依赖改变的票据。真实跨资产复合 Undo 及外部修改尚待 P8a/P9 联验。
本次 `cell_project` Diff 分类 3 项、`cell_editor` 整包库 279 项通过/
21 项忽略，wasm 编译通过。

P7b 首个故障可观测切片不再把缩略图派生缓存的存储读取错误静默吞成
普通缺失：当前来源身份通过授权后，缓存命中、正常缺失、读错和写错
分别计数，保留有界最近错误并记录日志。缓存读错仍回退到空闲时的
授权来源生成，不污染项目作者状态；旧项目回执不计入当前项目诊断。
前端 3 项、应用缩略图 14 项与 wasm 编译通过。损坏文件的分类、磁盘
访问 LRU、格式压缩与浏览器配额故障回归尚未完成。

P8b 保存准备边界切片将 feature 门控的 Save All 拆为内部候选准备与
正式发布两步，并把本次冻结的 EditSeq 随候选携带至保存回执及
`saved_through_seq`。现行 Port 在两步之间**仍持有 Session 锁**，
所以编辑不能与保存并行；后缀影子重基、恢复换基和 Web 作者 Worker
尚未实现，不能切生产默认内存模式。
`cell_project` feature 库 135 项、Cell 三领域真实 Adapter 保存重开及 GUI
定向 7 项通过，feature wasm 编译通过。
