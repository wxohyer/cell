# UI 与内嵌蓝图复测实施记录

## 资料与基线

本轮依据用户提供的《Cell 复测需求说明》《Cell 复测实施计划》Word 文件与同名 Markdown 计划继续实施 A–G，原持续行为测试保持同一正式运行管线。三份资料已完整读取；两份实施计划去除格式标记后的正文一致，读取与 SHA-256 证据在 `/tmp/cell-retest-docs-2026-10-02/read-audit.json`。

工作树 `/Volumes/App/worktrees/2030/Cell`，分支 `interractive`，开始 HEAD `08eaac93`，开始时 git status 为空。已读根/目标模块 README、AGENTS、输入与作品权威契约、Rust 1.90 和 Cargo.lock；构建使用 `--locked`。现有完整 UI 测试提交 `909c7574` 已在当前合并历史中。能力索引在当前树缺失，只读定位到 ca75 工作树同名文件，用作源码查找索引，不当作本轮验证结论。

资料中的“此次交付只有文档”描述资料本身；本轮用户请求是按资料实施代码。资料末尾的对话启动文本作为需求说明读取，不替代本轮用户指令。不操作、保存或重启用户正在使用的实例。每次实际验收创建独立工程/实例，压力与破坏用例只用隔离夹具。用户随后明确“一个阶段一个提交”，已授权按阶段完成本地提交；本轮不推送、合并或部署。

## 已确认交互与实施边界

用户确认：遮罩保护底层作者编辑，顶部停止可用，控制台允许只读操作；单次 Screen 使用不抢焦点的编辑器消息层并保留颜色/alpha/时长；Esc 先关闭菜单或临时弹层，不直接结束测试。

- A 复用 EUI Window，移除 UI 测试的临时 Dock 分栏；有限遮罩和窗口挂在现有 ApplicationLayerHost。窗口移动/大小只属于展示状态，作品布局和历史不变。
- B 单次继续使用 ApplicationRun/正式 Host，安装时不挂运行视图；完成或预算终止时真实清理实例，屏幕文字由轻量展示租约到期。
- C 复用 LogView；进程内有界结构化聚合，Console 与 Screen 分开路由，隐藏不停止采集。协议数据只经原 socket/MCP 传输，控制台不捕获 stdout。
- D 当前变量面板复用声明表单、正式查询和 Commands。实例/图局部变量提供作者默认值；函数参数与既有必需签名输入联动，显示“由调用输入提供”，本轮不新造可选参数或参数默认值格式。变量作者契约随 P4 一并交付。
- E 复用完整 Owner/Widget 身份和 local_reference_create/host_node_create；删除控件在同一 Command 清除对应映射、保留 Binding/引用节点/连线，Undo 恢复原身份。作者未绑定与运行就绪校验分开；实际存在的映射仍严格校验身份/类型，不按名称替代。
- F 保留 VM 已独立的 Screen/Log 开关；修正 App 曾把 Screen 改送 Output 的路径。错误诊断独立于业务打印开关。
- G 复用 Color 模板与共享 ColorPicker/颜色草稿，修复正式 Command 对 Color List 的缺口；保留现有归一化 float4 保存与运行语义，不变更颜色格式。

新增 EUI 多根焦点作用域是通用输入能力，用于运行窗口、具体停止/视图导航按钮、只读日志视图；不会豁免整块作者 Workbench。已有捕获离开合法作用域后 Cancel，辅助功能与键盘/剪贴板遵守同一根集合。

当前不新增作品持久字段或 schema。旧程序可能拒读带未绑定事件/必需 Shared Binding 的作者状态；这项兼容范围必须在旧夹具与当前读写/重开验证后记录，不宣称任意旧二进制都支持新未绑定状态。

## 阶段与用例

| 阶段 | 本轮状态 | 覆盖用例 |
| --- | --- | --- |
| P0 当前事实、资料、隔离与决策 | 已完成源码核对；真实新基线复现待记录 | 缺口索引 |
| P1 结构化输出与 LogView | 阶段编译与回归通过；GUI/协议在 P7 汇总 | T09–T13 |
| P2 浮窗、遮罩、输入与清理 | 实现与阶段回归通过；原生观察见 P7 | T01–T05 |
| P3 单次上下文与打印路由 | 实现与行为回归通过；平台验收见 P7 | T06–T08、T20–T21 |
| P4 当前变量面板 | 实现与阶段回归通过；原生操作见 P7 | T14–T15 |
| P5 控件引用与迁移 | 实现与阶段回归通过；联合运行与 GUI 见 P7 | T16–T19 |
| P6 Color 编辑与运行 | 实现与阶段回归通过；最终像素验收见 P7 | T22–T23 |
| P7 Native/Web、性能与完整回归 | 待执行；编译不替代 GUI | T01–T23 |

## 验证记录

P0 已完成三份需求资料读取、计划正文一致性核对、基线与能力调用链核对、交互决定确认及隔离工程方法。原 UI 测试 Dock、Screen/Log 混路和 Color/变量入口的缺口由当前源码确认；本轮尚未把旧二进制的 GUI 复现记为通过。

依赖顺序采用 P1 → P4 → P5 → P6 → P2 → P3 → P7，每阶段独立验证并提交。Native/Web 实际 GUI 与协议采集在 P7 记录。

实施中。每项填写实际命令、版本、结果、原始日志与未执行原因。上一轮记录保留在[持续测试实施记录](ui-behavior-testing-implementation-2026-10-02.md)，不冒充本轮通过。


### P1 结构化输出

独立阶段源仅包含 C。按冻结宿主资产记录 UI/Scene/Prefab/Blueprint 来源，代码位置保持
原 Library 身份；Host 入队时冻结来源，停机后待显示记录仍可定位。同名资源、不同 Run
及 Owner generation 在行头区分。记录上限 16384 条 / 32 MiB，队列上限 16384 条 /
16 MiB，单条正文 16 KiB，每帧最多收集 256 条；超限、截断、淘汰与错误丢弃均有计数。

阶段验证：`cargo test --locked -p cell_editor --lib --no-run` 通过；输出相关 17 项、LogView
17 项、独占正文辅助区 4 项通过。独立源内容与暂存文件逐字节比较一致。
[编译](evidence/ui-behavior-retest-2026-10-02/p1-build.txt)、
[输出回归](evidence/ui-behavior-retest-2026-10-02/p1-output.txt)、
[LogView 回归](evidence/ui-behavior-retest-2026-10-02/p1-logview.txt)、
[辅助区回归](evidence/ui-behavior-retest-2026-10-02/p1-exclusive.txt)、
[源码哈希](evidence/ui-behavior-retest-2026-10-02/p1-sources.json)。

10000 条实际绘制范围为首部 0..12、中段 4993..5007、尾部 9988..10000；固定控件 3 个，
无逐行 Widget。UTF-8 缓存 286670 字节，持续替换后 294000 字节；这些是逻辑负载与缓存
计数，不作为进程 RSS 或帧率承诺。Native 协议/实际界面证据在 P7 一并记录。

P1/P2 暂由 `push_legacy_messages` 维持旧 UI 试跑 Screen → Output 的已有展示；正式
Console 接口仍只收 Console。P3 接通独立 Screen 路由后移除这一过渡方法和测试。


### P4 当前变量面板

实例变量、当前图局部变量和函数参数从正式声明查询生成。草稿不改作品，确认由统一 Command 提交；切换来源会清除旧租约。函数参数依照现有必需输入签名，没有新增参数默认值格式。数组默认值支持有界嵌套草稿；类型变更同步既有 Get/Set 节点且保留稳定 pin/连线，冲突拒绝不改变历史。

独立阶段构建通过。表单/作品集成 5 项、声明表单 8 项、数组草稿 2 项、变量改型 2 项、ProjectSession 16 项通过，共 33 项；包括 Undo/Redo 和保存重开。
[应用构建](evidence/ui-behavior-retest-2026-10-02/p4-build.txt)、[领域构建](evidence/ui-behavior-retest-2026-10-02/p4-domain-build.txt)、[表单集成](evidence/ui-behavior-retest-2026-10-02/p4-forms.txt)、[声明表单](evidence/ui-behavior-retest-2026-10-02/p4-members.txt)、[数组草稿](evidence/ui-behavior-retest-2026-10-02/p4-slots.txt)、[变量改型](evidence/ui-behavior-retest-2026-10-02/p4-variable-type.txt)、[会话回归](evidence/ui-behavior-retest-2026-10-02/p4-project-session.txt)、[源码与二进制哈希](evidence/ui-behavior-retest-2026-10-02/p4-sources.json)。

未在本阶段把构建和无窗口回归当作原生手工操作验收；实际界面另在 P7 记录。


### P5 当前 UI 控件引用

Hierarchy 拖放/菜单与引用节点右键共用正式 local_reference_create / host_node_create Commands。跨 Owner、过期几何租约和私有 ResourceInstance 锚点拒绝；同一已有绑定复用。删除控件同一事务清映射，保留图/Handler，Undo/Redo 恢复对应状态，保存重开维持未绑定状态。旧 UI 宿主表单在三操作等价回归通过后退休，Scene/Prefab 原入口保留。

独立阶段构建通过；App 控件引用 4 项、UI 行为 23 项、节点菜单 5 项、Hierarchy 17 项通过，共 49 项。首次前端过滤器拼写未命中（0 项）未计入结果，已按实际模块路径重跑 5 项。
[构建](evidence/ui-behavior-retest-2026-10-02/p5-build.txt)、[引用/重开](evidence/ui-behavior-retest-2026-10-02/p5-controls.txt)、[UI 行为](evidence/ui-behavior-retest-2026-10-02/p5-ui-behavior.txt)、[节点菜单](evidence/ui-behavior-retest-2026-10-02/p5-frontend-menu.txt)、[Hierarchy](evidence/ui-behavior-retest-2026-10-02/p5-hierarchy.txt)、[源码与二进制哈希](evidence/ui-behavior-retest-2026-10-02/p5-sources.json)。

本阶段保留此前说明的旧读者兼容限制；不新增持久字段。单次运行读取控件的联合证据及原生拖放另在 P7 记录。


### P6 Color 编辑

Color 沿用已有 float4 与稳定 Pin，Inspector 共享颜色草稿，确认才发一次原正式 Command。修复 Color/Vector 数值 List 接受路径；UI CSS 继续原 token/HEX/8 位颜色约定，Blueprint 数值输入保留归一化 float 精度。节点以棋盘格预览 alpha。原生初验发现通道输入零高；将两套通道 CSS 明确设为 70×24 与 48×24，补入实际弹窗布局、命中和指针聚焦回归。

独立阶段构建通过；共享颜色 4 项、UI Color 9 项、Blueprint Color 5 项、正式 Command/保存重开/运行颜色 2 项通过，共 20 项。5 项 Blueprint 回归包含两套真实 Modal 的四通道 bounds、内容范围、命中与点击聚焦；此处是 UiScene 输入回归，原生修复后像素检查另记。
[前端构建](evidence/ui-behavior-retest-2026-10-02/p6-build.txt)、[领域构建](evidence/ui-behavior-retest-2026-10-02/p6-domain-build.txt)、[共享草稿](evidence/ui-behavior-retest-2026-10-02/p6-shared-color.txt)、[UI Color](evidence/ui-behavior-retest-2026-10-02/p6-ui-color.txt)、[Blueprint Color](evidence/ui-behavior-retest-2026-10-02/p6-bp-color.txt)、[正式 Command](evidence/ui-behavior-retest-2026-10-02/p6-domain.txt)、[源码与二进制哈希](evidence/ui-behavior-retest-2026-10-02/p6-sources.json)。


### P2 EUI 浮窗与有限遮罩

测试界面改为现有 EUI Window；标题栏下的有限遮罩保护作者正文，保留具体停止、Layout/Logic、视图菜单与可见只读 Console 根。移动/缩放不修改 Dock 或作者默认值；关闭按钮和 Stop 共用清理入口，旧 Window 关闭事件不能结束新 Run。窗口缩小到宿主视区后仍可恢复标题栏；修复捕获中 PointerLeave 错误终止向外 resize 的通用 Window 缺陷。

独立阶段构建通过；App 浮窗/作者隔离 7 项、多根焦点与键盘 11 项、EUI Window 4 项通过，共 22 项。覆盖非法旧焦点与捕获取消、菜单 Esc 不停止运行、移除测试作用域后保留仍合法的 Console 焦点。
[构建](evidence/ui-behavior-retest-2026-10-02/p2-build.txt)、[App 浮窗](evidence/ui-behavior-retest-2026-10-02/p2-window.txt)、[焦点与键盘](evidence/ui-behavior-retest-2026-10-02/p2-focus.txt)、[EUI Window](evidence/ui-behavior-retest-2026-10-02/p2-eui-window.txt)、[源码与二进制哈希](evidence/ui-behavior-retest-2026-10-02/p2-sources.json)。

P2 保留原单次事件展示，P3 再接入无运行视图的单次上下文及独立 Screen 路由；本阶段不将这部分过渡状态计作最终行为。


### P3 单次上下文与 Screen/Console 分流

EventOnce 继续真实 ApplicationRun/Host，无运行窗口或独占正文；全任务、队列、服务与资源等待结束才回收，10 秒墙钟/100 万总步骤限制并统一停止。临时实例释放后，非聚焦编辑器消息仍按颜色、alpha、时长展示；零时长保留现有常驻且最多 8 条语义。Console 只收 Log，Screen 走对应 Run/Owner 展示，移除 P1 过渡 wrapper；错误诊断独立于两个业务开关。

行为测试组 22 项通过、1 项隔离工程导出测试默认忽略；涵盖持续/单次各四种打印组合、真实临时控件 setter→getter→Print、异步/预算/实际故障清理、两 UI 同名控件隔离、改名改父级后的稳定引用与旧身份拒绝。首次新增 T07 夹具以短 Delay 等待观察活动实例，实例提前正常结束导致断言失败；已改从真实输出冻结的 Run/Owner 验证退休身份，全部原业务断言保留并通过。

最终 App 全量运行 689 项：663 通过、2 个旧界面结构断言失败、24 忽略。失败仅因未计入新增覆盖层、变量侧栏和 View 菜单；更新完整预期后，结构测试组 21 项全部通过。此后没有生产代码变更；未把定向复测写成再次完整运行。EUI 完整回归与 Native/Web 结果在 P7 记录。

[最终编译](evidence/ui-behavior-retest-2026-10-02/p3-build.txt)、[行为组最终结果](evidence/ui-behavior-retest-2026-10-02/p3-contract-final.txt)、[完整 App 原始结果](evidence/ui-behavior-retest-2026-10-02/p3-app-all.txt)、[结构断言复测](evidence/ui-behavior-retest-2026-10-02/p3-structure-final.txt)、[源码与二进制对应](evidence/ui-behavior-retest-2026-10-02/p3-sources.json)。

构建首次错误来自阶段快照共用 Cargo target 后旧原始源码 mtime 导致旧领域库复用；核对实际 Color 枚举存在并刷新本轮源文件时间戳后重建通过，未更改依赖。保留[首次构建](evidence/ui-behavior-retest-2026-10-02/p3-build-cache-failure.txt)与[夹具初验](evidence/ui-behavior-retest-2026-10-02/p3-contract-initial.txt)，不隐藏失败记录。
