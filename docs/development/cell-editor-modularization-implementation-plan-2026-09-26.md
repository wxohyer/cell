# Cell Editor 模块化与声明式界面补全实施计划

状态：第二轮源码走查后的实施计划，供评审；本轮未开始 Rust 改造。
基线为 `main@2d039d76`，工作区干净，沿用锁定工具链与 Cargo.lock。
本计划细化[已批准方案](../architecture/cell-editor-refactor-plan-2026-09-24.md)尚未完成的
M3/M5/M6/M7 及 M2/M4 的遗留门禁，不重做已经迁出的前端、CPU/GPU 缓存或缩略图协议。
首轮结论见[缺口审查](cell-editor-modularization-gap-audit-2026-09-26.md)。

## 1. 完成标准先于代码规模

目标是让 `cell_editor` 成为一次初始化、平台适配和 Workbench 装配层；三个编辑器拥有
各自完整的视图、工具、层级/组件库、Inspector 与交互会话，领域规则仍在无窗口核心。
以**当前实际运行 UI**为外观和交互基准；历史设计图仅作参考。已有文件搬迁不等于完成。

当前 `app/cell_editor/src` 有 72 个 Rust 文件、50,057 行，包含测试。行数用于观察趋势，
不作为验收指标；不能把一个大 Controller 原样搬到 shared，或删除测试来达标。

最终用以下修改场景检验边界：

- 调整工具按钮的位置、标题、图标、分组和锚点，只改对应前端模板/CSS；增加一条领域动作
  只改该前端及必要的核心命令/Adapter，已有提交能力不要求修改 app 的领域 switch。
- 增加一个 Blueprint 字段或 UI Slot 编辑器，只改所属核心/前端及字段模板；普通字段的
  结构可在 XML 中阅读，不能全部隐藏到一个自定义 Inspector 叶节点。
- 新增只读预览只需在 Preview 模块实现和注册；Browser 使用原兴趣/结果协议，Host
  只装配能力，不新增格式专属加载器。
- 切 Tab 保留同一文档视图和静态资源；普通字段值变化不解析 XML/CSS、不重建整棵
  Inspector，不重读已驻留模型或重新上传未变化的纹理。
- GUI、CLI/Agent 和无窗口测试使用相同领域准备与 Project Command；全产品仍只有一个
  ProjectSession、一个作品历史与一个设备域提交入口。

## 2. 第二轮补充与需要改进之处

| 优先级 | 新补充/修正 | 当前源码依据与影响 |
| --- | --- | --- |
| P0 | 分开控件复用身份和编辑租约 | [TemplateInstance](../../frontend/shared/src/lib.rs) 尚无动态行协调。选择 generation、作者 Revision 若作为重建 key，会在确认后重建输入控件。它们应校验 Draft/回执，不能决定普通值更新是否重建 |
| P0 | 保留 WidgetId 还不够，必须保护编辑缓冲 | [TextInput::set_text](../../eui/src/widgets/text_input.rs) 会重置光标/选区；活动 IME、光标、未确认文字不能被绑定回灌覆盖。测试须检查实际编辑状态 |
| P0 | 动态模板须纳入主题、命令、绑定和卸载生命周期 | [BuildOutput](../../eui/src/declarative/builder.rs) 已有这些索引，但主题 prepare/apply 是内部接口；现有 TemplateInstance 使用默认主题构建且未被三前端生产文档采用。只补 EUI 窄接口，不能复制 CSS/主题运行时 |
| P0 | 明确核心、前端与 Host 的命令边界 | [Blueprint 请求构造](../../app/cell_editor/src/project_controller/blueprint_author.rs)、[UI 请求构造](../../app/cell_editor/src/project_controller/ui_author.rs)仍在 app。可复用领域准备/校验应归核心；前端只解释意图和 Draft；Host 保留唯一调度和结果消费 |
| P0 | 按权威 Diff 精确失效，保留并发校验 | [通用命令回执](../../app/cell_editor/src/project_controller.rs)仍调用 `invalidate_scene_snapshot`，并连带失效 UI；Scene 又以全局项目 Revision 判断快照可编辑。不能直接删刷新或给旧快照偷偷换 Revision |
| P1 | 注册应包括视图生命周期与 Inspector provider | [注册描述](../../frontend/shared/src/lib.rs)当前只有 `descriptor/accepts`；[EditorDocuments](../../app/cell_editor/src/editor_documents.rs)仍逐域创建、同步和处理 Scene 交互。需要可测试的模块贡献与窄端口 |
| P1 | 缩略图策略、资源图读取尚未完全归位 | 兴趣/重试/持久读写状态机仍在 [app 缩略图控制器](../../app/cell_editor/src/project_controller/asset_thumbnails.rs)；[AssetResourceSnapshot](../../editor/scene/src/asset_resource_snapshot.rs)仍依赖 Scene loader；高斯解码部分绕过共享 CPU cache |
| P1 | Web 后台 CPU 隔离和缓存命中优先级不足 | [ProjectTaskHost](../../project/src/task_host.rs) Web 使用 `spawn_local`，不能隔离解码 CPU。当前热缓存读取也受生成的 300ms 空闲门槛限制；需要分别调度读取与生成 |
| P1 | 缓存故障可观测性、逐出策略与格式需明确 | [缓存](../../frontend/asset_preview/src/thumbnail_cache.rs)现为原始 RGBA、路径顺序逐出，部分 I/O 错误被忽略；已有协议可复用，但与目标压缩/LRU/退避仍有差距 |
| P1 | 验收须从旧 smoke 补到真实交互 | M7 的 200 节点离屏 GPU 计时、CPU 资源探针、缩略图可见均有价值，但不证明三域窗口响应、真实磁盘命中和多消费者压力全部通过；历史测试不当作本次 HEAD 复验 |

另外，根 README 仍列旧核心目录与独立 workbench；shared README 将模板描述为已被生产
前端使用。阶段 P0 要校正导航和“已有/待实现”表述。完整声明式化不要求给 Scene 添加
目前不存在的 Palette，也不要求把高频画布绘制改写成普通 Widget 列表。

## 3. 最终责任表与窄接口

| 所有者 | 保留/接管 | 不能接管 |
| --- | --- | --- |
| `cell_project` + 各 `editor/*` Adapter | 已接受作者状态、权限、修订、Diff、历史、恢复和发布；领域核心提供无窗口请求准备/校验 | Widget、焦点、GPU、平台文件对话框 |
| 三个 `frontend/*` | 每文档选择、视图偏好、交互 Draft、Inspector/层级投影、声明式模板；意图携带完整目标和冻结基线 | 第二份作者正文/Undo、独立可写 Session、持久规则 |
| `frontend/shared` | 模板实例、字段/回执身份、生命周期共同协议；满足多个消费者的展示机制 | 按三个领域分支的万能 Controller 或 ServiceLocator |
| `eui` / `eui_components` | 基础构建/主题/焦点/布局；通用属性行、三轴/对齐/Anchor 等小控件 | 项目授权、目标修订、领域命令 |
| `editor/resources`、Preview 读取服务 | 授权读取协议、内容证明、共享 CPU cache、只读作业；Preview 拥有兴趣/缓存策略 | 项目写权限或第二套资源池 |
| `render` | 设备域、共享 GPU 表示、消费者责任账、预算、FramePins | Project 查询、作品生命周期 |
| app Host | 唯一 Session、作品命令调度和设备的装配；平台 I/O、Workbench/Tab、全局 Inspector 焦点归属、跨模块路由、GPU submit；消费每笔写结果 | 字段标签/Slot/TRS 规则、节点族属性构造、领域层级操作解释 |

允许保留简短、类型化的 Host 路由。退出条件是其中没有领域行为；不强制消灭 `enum`、
引入动态插件 ABI 或为每个函数发明 trait。现有 UI/BP `Clone` 视图是共享 handle，不能将它们
误报为第二份作者文档；要收敛的是 app 与文档 Host 重复维护的活动视图 key 和同步规则。

拟议最小协议（名称以实施时现有 API 为准）：

- 模块贡献资源匹配、文档工厂、主/侧栏模板、Inspector provider 和命令映射。先以 Scene
  验证 create、activate/deactivate、sync、close、局部帧需求，再从实际第二消费者抽共性。
- 文档视图接收只读项目/资源/View 身份和已授权快照；请求经窄读取/命令/用户偏好端口
  交回 Host，不获得整个可变 `ProjectController`。CPU 读取与 GPU 编码接口分别注入。
- Host 持有统一命令票据（原项目、文档、目标、基线与请求身份）。Project 完成后先消费
  确定结果、历史与项目投影，再向仍匹配的视图发送展示回执。关闭/切 Tab 只能取消 Draft
  和视图订阅；已经发出的写操作仍须排空结果，未知写结果不得重试。
- 核心请求规划返回与现有 Adapter 等价的 Project Command/Diff；迁出时删除 app 旧映射，
  不在前端和 CLI 各复制一份规则。继续复用 Scene 的既有 `SceneEditRequest` 准备入口。
- 作者命令维持串行；独立的有界读取/Worker/缩略图任务不占用作者命令 busy 门禁。
  可以复用 TaskHost 机制，但不能把所有工作压进同一把作者锁，亦不能由各前端并行写 Session。

P1 起就明确两种版本/结果合同，避免 P8b 再次改造整条回显链：当前耐久路径携带
`ProjectRevision + 作者 revision`，以 `Applied` 表示耐久成功；内存优先路径携带
`published_revision + ProjectEditCursor(session, seq) + 作者 revision`，以
`AcceptedInSession` 表示被唯一会话接受。前端不能自己分配、拼接或提升任一修订。
`RecoverySynced(seq)` 只改变可恢复前缀；`Published(saved_through_seq, head)` 只确认
冻结序号之前的保存，更晚编辑仍为 dirty。后两者是获批目标回执，不声称当前产品已完整接入。
P8a 的投影衔接同时检查对应模式的连续性、目标身份和授权，不能只比较 published Head。

Scene 现有 `prepare_scene_edit` 包含耐久 `prepare_command` 调用。P2 可继续使用原路径，
但要标出可复用的领域请求规划边界；P8b 复用同一规划后进入内存接受端口，不调用耐久
prepare 来假装延迟发布，也不在前端复制 Scene 规则。

## 4. 可直接阅读的界面结构

三个前端以如下文件分工组织，布局结构是真实生产入口而非占位示例：

```text
frontend/<domain>/ui/
  document.eui.xml      # ViewportTools → 内容叶 → AnchorPanel 工具层
  toolbar.eui.xml       # 当前按钮、播放/缩放控件、分组和锚点
  hierarchy.eui.xml     # 容器、搜索/动作及数据驱动树入口
  inspector.eui.xml     # 分组、状态、固定字段与动态行挂载位置
  fields/*.eui.xml      # 数值、文本、布尔、资源引用等所需字段模板
  editor.eui.css        # 尺寸/间距/颜色 token/状态
  palette.eui.xml       # Blueprint 节点库、UI 组件库；按实际功能提供
```

Scene 另声明现有显示设置与特效绑定对话框。Canvas、Gizmo、真实作品预览、复杂树/可见
列表可以是带类型化展示模型的专用叶；普通字段/按钮/分组不能藏在万能叶中。复用现有
`ViewportTools` 的 Content/ToolLayer，单一 `OverlayPanel` 根、中间编辑内容、顶层
`AnchorPanel`。工具空白穿透、按钮/禁用按钮阻断、局部裁剪、分屏和全局 Popup 规则维持。

无需新建第二个 `UiRuntime`：主 Workbench 的模板都挂到同一个 `UiScene`。
被编辑 UI 作品当前独立的预览 UiScene 保留，这是作品预览，不是额外编辑器外壳。
拼装模板通过统一模块挂载处理，逐步移除 app 中按三个 Inspector 做字符串替换的特殊逻辑。

文档视口与公共侧栏采用不同生命周期：每个文档保留自己的内容/工具模板实例；Workbench
中各领域的 Inspector、Hierarchy、Palette ToolView 保留一套根实例，投影到当前活动文档。
切活动文档时先按输入契约取消未确认 Draft、结束 capture/IME、保存该文档的滚动/折叠偏好，
再以新的绑定 epoch 切换只读投影和字段行，按当前焦点行为恢复导航状态。已发送命令交 Host
消费，旧 Widget Action/回执不能命中新文档。ToolView 跨侧栏停靠移动继续移动原根，不能重建。
分屏由当前焦点决定侧栏投影；Host 的 Browser/Editor 全局 Inspector 归属仲裁保留。

已批准的专属 Inspector 增强也要逐项承接，不能随模板迁移遗漏：

| Inspector | 已有行为保全 | 待补项与落点 |
| --- | --- | --- |
| UI / P5 | 父 Slot 识别、对齐选择、Anchor 预设及现有字段 | 四边 Margin 小编辑器与关联修改、尺寸单位/填充分工、父容器专用字段；联动操作一次确认/Undo，保矩形转换继续校验几何租约。多选只接已有原子语义，不支持项明确呈现原因 |
| Scene / P3 | 当前 XYZ 行、Local 单位、稳定材质槽/继承/无材质/覆盖/pin、只读 Mesh 摘要 | 行重置与缩放比例锁复用完整 TRS Draft；资源定位/预览/选择行与槽缩略图按稳定身份接入。只改位置/缩放保留未编辑四元数；不顺带增加 World 编辑或新的持久组件格式 |
| Blueprint / P4 | 当前 bool 复选框、节点族字段、Pin 默认值与运行诊断 | 用类型化 schema/模板表达只读、连接后的默认值可编辑性、数值 step/format 和诊断；规则取自核心，不在模板中猜值类型 |

这些增强在所属阶段先以当前界面制作增量设计和功能清单，分别记录结构迁移与新增视觉差异；
各子阶段单独提交和验证，不借重构更换整个 Workbench 风格。

### 模板与字段状态合同

| 对象 | key / 生命周期 | 更新规则 |
| --- | --- | --- |
| 解析模板 | 模块/模板 ID + 内容版本 + 必要的工厂/schema 兼容版本 | 只缓存不可变 UiDocument/StyleSheet；作者 Revision 和主题不引起重新解析；缓存有界 |
| 挂载实例 | 文档 ViewInstance 或公共 ToolViewInstance + 模板实例；本地 XML id、SourceElementKey 只在此域内有效 | 每次新文档生成独立 WidgetId，重复激活保留内容根；公共侧栏重绑投影；卸载清命令/绑定/浮层订阅；SourceElementKey 不充当持久字段 ID |
| 动态行 | 挂载实例/所绑定 View + 完整目标身份/规范化目标集合 + field key + 编辑器模板类型 | 多选集合按完整身份排序去重，仅语义相关时纳入 primary/父 Slot schema；普通值变化原位更新；只有目标、字段集合、顺序或类型变更才增删/重排；未变行保留真实 Widget 对象 |
| 编辑租约 | 项目/文档/完整目标 + 原作者基线 + 选择/焦点/交互 generation | Begin 冻结；Confirm、冲突和迟到回执校验。Revision/generation 不作为值更新的控件重建条件 |
| 字段值 | 已授权值、局部 Draft、提交中展示覆盖与诊断 | 活动输入不被后台绑定覆盖；相同值不调用破坏光标的 setter；选择失效明确清旧值/诊断，不能依赖缺失绑定自动清除 |

动态行宿主复用 EUI 容器/构建索引，补最小 keyed 插入/移除/重排能力；不写第二套
通用虚拟 DOM。结构变化需清理被移除行的焦点、capture、Popup、命令和绑定。
主题切换由 EUI 对主模板与已挂载子模板统一预检，再应用 token/样式，避免半边变色；
首次构建使用活动主题。大量树/资源项按可见投影或预算实例化，不能因声明式化变成
每条数据永久分配一组 Widget；绑定回收与 Action 查找成本同时纳入测试。

## 5. 分阶段实施与提交

每行是一项可解释、可回退的阶段提交。若某行需要拆分，先在该阶段任务清单明确子阶段与
各自退出条件，每个子阶段提交一次；不得用“文件已移走”关闭功能阶段。

| 阶段 / 依赖 | 施工范围与删除项 | 退出证据 |
| --- | --- | --- |
| P0 基线与门禁 / 起点 | 核实当前运行三域功能/窄窗口截图；列文件和状态所有权；校正文档；增加声明式生产挂载、边界和计数的检查入口 | 功能矩阵、源码 SHA/二进制摘要/fixture、已知失败有记录；测试/生成物与生产源码分开统计 |
| P1 静态模板与模块合同 / P0 | 扩展现有 TemplateInstance 的主题、作用域、命令/绑定及卸载；模块注册接工厂/生命周期/Inspector 槽，明确双版本票据。只补 Scene 首个消费者需要的最小协议 | 同名本地 XML id 的双 Tab 命令不串；当前深色主题正确；同值绑定保留光标/IME；关闭不遗留索引/Popup；内容根创建一次、激活不重建 |
| P2 Scene 固定结构与所有权纵切 / P1 | 文档工具/显示设置/层级/Inspector 固定区及特效对话框外壳转模板；迁出 SceneUi 与 Scene 视图生命周期/交互，标出 SceneEditRequest 的纯规划边界；拆选择/Draft 与 Host 读取状态；动态行留 P3 补全 | app 不再解释已迁字段与 Gizmo/播放行为；单独挂载、保存重开、写入途中切 Tab/关页/切项目、工具遮挡/空白穿透、现行截图和帧成本通过 |
| P3 动态字段底座与 Scene 补全 / P1、P2 | 按稳定 key 协调行、类型化 FieldSpec/值/诊断与独立 EditLease；接入 Scene 剩余材质槽/特效动态字段；复用已有输入小控件适合部分，避免全量 rebuild_body | 同值/普通 Revision 更新保留 ID、光标、IME；插入/重排不影响其余行；移除清命令/绑定索引，同名 XML id 的新行不接旧 Action；槽身份/继承/覆盖/pin 正确；绑定查找和实例数有界 |
| P4 Blueprint 完整纵切 / P3 | 文档/工具/层级/节点库及节点族 Inspector 转模板；迁出前端输入/Draft/运行投影；命令规划归 editor/blueprint，删除 app 旧字段映射与活动 key 分派 | bool/文本/数值、Pin、选中/拖动/连线、运行状态、Undo/保存重开；写入途中切 Tab/关页/切项目；大图缩放/pinch 与焦点；增加字段无需改 app |
| P5 UI 完整纵切 / P3、P4 | UI 外壳/工具/层级/组件库/Slot Inspector 转模板；父容器 schema 和布局小控件由 UI 前端组合；命令规划归 editor/ui；保留作品预览及字体/图片共享 | 根无 Slot；父槽改变、多选既有语义、对齐/Anchor/Draft/层级拖放正确；写入途中切 Tab/关页/切项目；IME/撤销/保存重开；预览不因外围声明式迁移重建 |
| P6a Browser/Preview 策略归属 / P1、三域端口稳定 | 迁缩略图兴趣/重试/内存 LRU/读-GPU-写状态机与预览读取策略；Host 注入授权、store、执行和 GPU 帧服务 | app 只转交请求/回执；原 Browser/Preview 功能保全；同 key 去重、独立取消、项目切换迟到结果和权限回归 |
| P6b 中立资源读取 / P6a | 分开 AssetResourceSnapshot 通用依赖读取与 SceneLoadPlan/实例遍历；高斯解码纳入现有 ResourceCache，明确表示键与预算 | 无 editor/resources→Scene 反向边，无第二 cache；同模型/高斯跨文档读/解码去重及合法精确旧版本可证 |
| P7a CPU 后台协议 / P6b | Native 线程与 Web 解码 Worker 共享不可变、有身份/字节/像素及单批时间预算的只读任务和取消检查点；由唯一会话授权并完成复核，解码 Worker 不持可写 Session；GPU 留 Host | 重解析/解码不占 Web 主线程；取消/worker 崩溃可恢复，复制/转移计入 scratch/在途峰值，结果只装入匹配订阅；此 Worker 不替代 P8b 作者会话 Worker |
| P7b 派生缓存完备性 / P6a、P7a | 磁盘命中队列与空闲生成队列分开；Browser 局部安装；补失败/配额/退避计数、访问批记与 LRU；对小图压缩成本作实测决策 | 热命中零模型 payload/decode/GPU 重渲染；删除/损坏/依赖或 generator/profile/配方升级按受影响可见项再生；Draft 不写正式 AssetRevision 缓存；同键并发幂等/半写恢复；格式/逐出偏离落 ADR |
| P8a 精确回执失效 / P2、P4、P5 | 以完整权威 Diff 描述受影响资产/域/依赖，更新对应视图/缓存；对未变化投影建立经过 Project 验证的基线衔接，删除通用跨域失效路径 | BP 改值不重载 Scene/重建 UI；Scene 改材质不重建 BP；Undo/保存/外改仍正确；无法证明未变时安全刷新，不伪造 Revision |
| P8b 作者会话与保存联验 / P8a | 衔接既有[内存优先施工](editor-memory-first-implementation.md)：Web 唯一可写 ProjectSession 的 DedicatedWorker、单写者租约/串行队列和主线程只读投影；接有序 Accepted/Recovery/Published、保存冻结/重基与恢复，复用领域纯规划 | 保存中继续编辑、崩溃恢复、关闭重开、多 Tab/外改；分别验证迟到/未知 Applied、AcceptedInSession、RecoverySynced、Published 结果与原会话/冻结序号归属；满足后才切默认 |
| P9 总验收与清理 / P2–P8 | 删除替代实现/过渡 alias；运行依赖/文档/跨 crate 门禁；按真实项目完整功能、声明式覆盖、资源压力和长尾矩阵验收 | 三前端 XML/CSS 可读可单测，app 仅合法 Host；功能/保存/性能/资源证据均关闭后再交用户最终手工验收 |

P8 的观测与设计可在 P0 开始，迁移过程中发现失效回归立即处理；不能等到最后才测性能。
P8b 属于已经批准的底层作者会话工作，不新建另一种持久模式。若其门禁尚未满足，明确保留
现行耐久语义并报告阻断，不将“结构已拆开”当作整体编辑响应目标完成。

## 6. 性能、资源与功能门禁

每阶段都记录同条件前后数据：同源码来源可追溯的可执行文件、同项目/输入序列、相同质量、
预算、平台和构建 profile。至少 5 组交错对照；长尾样本量须足够，60 帧 smoke 的 P99
仅作排错，不替代最终门禁。若结果在噪声内或相互矛盾，补样本并保留全部原始结果。
继承获批方案的硬门禁：P50/P95/P99 和最长帧全部与旧基线比较；旧基线更快时以旧基线
为准，达到固定阈值不能抵消退步。可重复的长尾或长帧恶化直接判阶段未通过。

| 检查 | 必须证明的行为 |
| --- | --- |
| 输入和局部回显 | 分开计输入→Draft 可见、确认→Session 接受、回执→局部可见帧；暖态接受 P99<1ms、可见 P95≤1帧/P99≤2帧的原目标保留。记录实际呈现观测边界，GPU completion 不叫最终显示 |
| 声明式工作量 | 同文档激活 100 次内容模板及公共侧栏根的 parse/build 不增加；侧栏仅在目标/字段集合/schema 变化时增删对应行，分别记录行构建；普通值更新 parse/整树 rebuild=0，未变行 ID 和编辑缓冲不变；树克隆/布局/绑定扫描可检查 |
| 真实三域输入 | 拖动、缩放/pinch、工具与 Popup 遮挡、键盘/IME、取消/冲突、多选已支持行为、Tab/分屏、命令完成后回显；Native/Web 各自验证 |
| 作者状态 | GUI/无窗口命令等价；Draft 更新和取消不改作者/历史；确认一次事务；保存、关闭并重开验证值；权限变化、切项目后迟到 Applied 消费，不吞已确认修改 |
| 多消费者资源 | 内燃机项目副本、两 Scene 和模型/材质/Prefab/FX/高斯预览；合法版本、兼容表示已驻留且无预算驱逐时，100 次热 Tab/Transform 修改不新增静态 payload/decode/upload；动画时间、相机、FX seed 不串；关一页不影响其他 |
| 精确资源更新 | 改 sampler 不上传像素；改 Transform 只允许必要的实例/动态 uniform 更新，不重建静态 mesh/material；改单贴图只更新相关绑定/缩略图；固定旧版本仍正确显示 |
| 回收和故障 | 最后消费者退出且 GPU fence 完成后计账回落；低预算/设备丢失/读取取消/解码失败/缓存配额无崩溃循环；账本峰值与驱动 VRAM 指标分开 |
| 缩略图干扰 | 冷生成/热命中/禁用三组；热命中仍允许小图读/解压/图集上传，禁止多余模型解码/重渲染；无该链路造成的 Web >50ms 同步长任务 |

P0 对既有功能逐项列矩阵，至少包含 Blueprint 节点/Pin/运行、UI 布局/绑定/预览、Scene
TRS/层级/材质/动画/Prefab/特效/高斯、Browser 导入导出包/图片/模型/右键操作和全部预览类型。
外观冻结不妨碍批准的 Inspector 小控件增强；新增视觉差异应单独标注，不混进结构迁移。

验证入口以[当前验证矩阵](validation-matrix.md)为准：构建前 `python3 scripts/check_environment.py`
确认全部 LFS，随后锁定工具链并使用 `--locked`。阶段运行受影响核心/前端/应用调用方测试，
共享代码增加 wasm 检查；文档改动运行 check_docs/diff。P9 再运行 workspace/all-targets，
不把它当作原生窗口、浏览器、GPU 和恢复测试的替代。

```bash
python3 scripts/check_environment.py
python3 scripts/check_docs.py
python3 scripts/workspace_dependencies.py --check
cargo fmt --all -- --check
git -c core.fsmonitor=false diff --check
cargo test --locked -p editor_ui_shared -p eui -p eui_components
cargo test --locked -p blueprint_editor -p ui_editor -p scene_editor
cargo test --locked -p blueprint_editor_frontend -p ui_editor_frontend -p scene_editor_frontend
cargo test --locked -p editor_resources -p asset_preview -p resource_browser -p scene_view
cargo test --locked -p cell_editor
cargo check --locked -p cell_editor --target wasm32-unknown-unknown
```

这些命令是后续阶段入口，本次静态走查没有执行或宣称通过这些 Rust/GPU/真实窗口测试。
每个实施提交附代码所有权变化、已删除入口、功能证据、性能/资源计数和未验限制；未通过
门禁的阶段保留“进行中”，不让文档的“已提交”替代“已完成”。

## 7. 风险、迁移与回退约束

| 风险 | 实施约束与回退 |
| --- | --- |
| 单纯挪文件仍耦合 app | P0 建立“状态/入口→唯一所有者”清单并纳入依赖/边界检查；每次交付列删除的 app 行为入口。新模块不得反向依赖 app，不将前端列为检查器豁免 |
| 模板替换丢焦点或破坏布局偏好 | 挂载失败在安装前返回，保留现有视图；一次文档只启用一条生产路径。沿用原 ToolView、命令与偏好 key；确需改 key 时提供显式映射。用当前截图、输入状态和 Tab 停靠回归证明 |
| 读写归属迁移造成已确认数据丢失 | 先建立请求/回执身份，再迁状态；文档 close 不释放 ProjectSession 的 dirty 作者根。切回旧代码前先明确会话/保存/恢复状态，不能通过销毁 future 或回退进程丢弃已接受修改 |
| Deferred 与 Durable 被混用 | 会话模式在打开时显式选择，旧 Applied 含义保留；Remote 未具同等能力时显式 Unsupported，不能静默落回全量写入或把内存成功当耐久成功。P8b 未过门禁前不切产品默认 |
| Worker 只在开发环境可启动 | 将 Web bundle/Worker 资源打包、加载错误、重载、消息转移与主线程设备边界列入 P7/P8 真浏览器验证；CPU Worker 不建第二可写会话或额外 GPU 设备 |
| 派生缓存变更误伤工程或其他用户 | 仅改可丢弃的 cache schema/generator version；按用户/项目命名空间隔离，命中仍需授权。清缓存不得改 Catalog、Undo、恢复日志或 `.cellpack`；原始作者格式不因界面重构变化 |
| 最后才发现性能退步 | P0 采基线与工作量计数，各领域迁移立即复跑对应输入；回退以单阶段提交为单位，修正后重验，禁止降画质/增预算/少校验换取通过 |

阶段证据固定记录：编译、自动测试、真实 Native、真实 Web、视觉、性能、资源/故障恢复
分别为“通过/失败/未验证”，并附源码 SHA 和复现命令。P9 只有所有适用项关闭才标完成；
环境不可用时记录具体限制并继续不依赖该环境的阶段，不把未验项自动标绿。
