# EUI 通用规范问题修复

## 基线与范围

本轮从 `846a08a3` 开始，按源码审核确认的 A01–A12 修复，不升级依赖或改作品格式。
58 个公开入口的按需编译边界保留；正式输入仍经过 UiRuntime/UiScene，Widget 不接管
Project Command、作者正文、历史或持久化。修复以[组件公共契约](component-contract.md)为准。

生成物根为 `/Volumes/App/codex/eui-conformance-fixes-2026-10-27/`，独立 QA 的命令、
源码指纹、原失败、复跑、包身份和运行限制分别记录；旧审核反例保留在原审核目录。

## 分组实施

| 审核项 | 最终实现边界 | 当前验证状态 |
| --- | --- | --- |
| A01 Image | 有界整数 tile 索引、16,384 候选预算、非法整幅拒绝；部分 tile 按完整 UV 子图镜像 | 已修复，自动回归关闭；平台范围见下文 |
| A02 InputNumber | 取消携带恢复 Number，绑定按序回收；不混淆取消、拖动确认和 Enter 提交 | 已修复，自动回归关闭；平台范围见下文 |
| A03 按钮身份 | 共用 Pressable 只接纳 Primary；混合按钮与取消后迟到 Up 不误激活 | 已修复，自动回归关闭；平台范围见下文 |
| A04 Typography | disabled 退休编辑/IME/press/旧租约；用户取消文本也回收到绑定模型 | 已修复，自动回归关闭；平台范围见下文 |
| A05 Select | 触发器 bounds 参与统一关闭例外，完整点击只关闭一次 | 已修复，自动回归关闭；平台范围见下文 |
| A06 Modal | 两个关闭策略有独立字段所有权，构造/主题变化不覆盖，完整 style 接管仍明确 | 已修复，自动回归关闭；平台范围见下文 |
| A07 浮层关闭 | 关闭核当前屏障/候选/指针位置；成功后刷新 manager/index/focus scope | 已修复，自动回归关闭；平台范围见下文 |
| A08 Radio | Escape/失焦取消按压，辅助 Activate 与正常激活共用一次选择路径 | 已修复，自动回归关闭；平台范围见下文 |
| A09 导航 | List/Tab 手动激活、Collapse 逐标题键盘/语义目标，焦点与选择分开 | 已修复，自动回归关闭；平台范围见下文 |
| A10 Descriptor | List/Tab 兑现根 disabled 和实际动作；拆除 Menu/Tree 伪通用属性声明 | 已修复，自动回归关闭；平台范围见下文 |
| A11 Tree/语义 | TreeNode 禁用仅作用本项；Scene 始终保留真实 owner/结构祖先硬门禁 | 已修复，自动回归关闭；平台范围见下文 |
| A12 失效 | Typography/Badge 纯颜色只 Paint，真正字体/留边/模式/内容变化仍 Layout | 已修复，自动回归关闭；平台范围见下文 |

C01 保留 Message 有明确原因的生命周期通知：到期、容量淘汰和显式销毁不冒充用户编辑。
公共契约写清例外，新回归检查 Closed(Evicted) 的真实身份、原因、一次性和零用户值提交。
未确认的 InputNumber `set_step` 待释放 click 边界未当作确定缺陷扩修。

## 兼容与策略

- ListView、TabView 采用手动激活：方向/Home/End 移动可用项焦点，Enter/Space 确认。
  程序 setter 保持静默，宿主仍可投影已选禁用项或活动禁用页；用户操作不借此获得权限。
- Tab 子页的 `disabled` 只控制页签用户激活，不隐式改写内容；根 TabView `disabled`
  禁用整个保留子树。Collapse 复用原 active-keys/手风琴和 Expanded/Collapsed 协议。
- Menu 只声明现有 mode/selectable/selected-key；Tree 根的初始数据仍来自 TreeNode 子项。
  未新增通用 items/绑定能力，也不让元数据虚报未消费属性。
- 虚拟语义层级由控件提供条目策略；真实 Widget 的 enabled 和结构祖先禁用仍向下生效。
  语义父项 disabled 不额外覆盖独立子项，指针、键盘和辅助技术使用相同可用性。
- Image 超预算只拒绝本次图片 quad，不改变源数据、图集或其它场景；完整原子拒绝后可由
  合法参数恢复。负 spacing、offset、clip、flip 和透明度正例独立验证。

## 回归与运行门

新增回归位于 `eui/tests/conformance_{image,input,display,overlays,navigation,contract}.rs`。
Image 原死循环输入只在有超时回收的独立子进程运行，不投递到用户真实编辑器。
其余反例通过公开 API、真实 UiRuntime/Collector 和语义动作复现，保留正常操作正例。

独立 QA 按 default/all-widgets、受影响调用方、wasm、Native 与实际浏览器分轨执行。
正式 Showcase 中没有暴露的精确配置，由真实 Scene 自动门验证，不把代表性 GUI 操作
扩称为全部 12 项手工验收。编译、自动回归、实际运行、视觉和听觉的未验部分分别报告。

首轮 focused-r1 在编译阶段发现 Descriptor 的 CloseRequested 枚举未进入局部作用域，
未执行测试，不计通过；后续修正及复跑日志保留。最终结果由本页后续验证表更新。

## 最终验证

针对回归已执行：Input 6/6、Display 6/6、Navigation 8/8；最终受变更影响的
Contract 5/5、Image 7/7（另1个ignored child由父测试实际执行）、Overlay 8/8。
默认构建的EUI lib/tests命令已通过，单元库889 passed、7 ignored；所有harness记录
合计1139 passed/0 failed/9 ignored，包含子入口记录，不作为唯一用例总数。
全控件 EUI lib/tests/examples 已通过：单元库1018 passed/7 ignored，所有harness
合计1346 passed记录/0 failed/10 ignored，不将子入口重复记录当作唯一测试数。
新关闭入口的scope-refresh内核回归已实际执行。受影响调用方与wasm自动门也已完成；
Web代表性交互通过，Native仅部分实际验收，具体范围与工具限制见最终平台结果。


### 原失败及修复复跑

- focused-r1 在枚举引用处编译阻断，未执行测试。
- focused-r2 暴露新测试夹具的 Select 构造参数和自有 Vec2 API 不匹配，保留原日志，
  仅适配测试公开 API 后复跑。
- focused-r3 的输入6、展示6、导航8及公共契约4通过；Image UV对称和嵌套第二次Escape失败。
  Image 原算法对部分 tile 仅交换裁后UV端点，已按完整子图镜像；浮层关闭原来只有Action，
  未保证manager刷新，已补统一owner Paint后置条件。原断言保留。
- 独立QA额外证明Typography用户取消有同族绑定回投，保留原动作协议并补专用恢复适配器。
- focused-r4 的Image7、Overlay8、Contract5全部通过，原输入/展示/导航正反回归也在最终
  all-widgets门再次通过；Image ignored child由父测试实际执行并有截止。


### 受影响调用方与跨平台编译

- 独立调用方门已通过：cell_player（ui/all-widgets）18/18，eui_components当前组合316/316；
  UI frontend为201 passed/1 ignored/2项明确过滤的旧基线，不宣称未排除整库全绿。
- EUI默认wasm与完整Showcase wasm检查通过。既有字体/vendor告警保留，没有为清警告扩大修复。
- 独立重编译的原审核反例已转为满足规范的正反检查：Input4、Display3、Overlay3；
  Typography绑定取消回投原值通过；原Image tiny与正常对照均在独立5秒截止内返回。
  原未定案set_step及旧Message“所有动作都为空”绝对断言不计合规缺陷。
- 从稳定代码提交构建的新包已分别记录：Web代表性交互通过，Native部分实际通过后遇到工具限制。
  自动门不替代其未执行的实际交互或视觉证据。


## 最终交付与平台结果

稳定代码提交为 `76002e77`。五个可回退边界分别为：

| 边界 | 提交 |
| --- | --- |
| Image 有界平铺及部分 UV 镜像 | `88ceec97` |
| 基础输入身份、Radio 与取消绑定 | `1e237820` |
| Typography 禁用和展示失效粒度 | `35f43868` |
| 浮层触发器、隔离与关闭收尾 | `d98bc346` |
| 导航、语义及声明式合同 | `76002e77` |

完整命令、返回码、签名身份、Wasm 哈希和运行边界见
[交付证据清单](evidence/conformance-fixes-2026-10-27.json)。此后的验收文档更新不改变已验证的生产字节。

### Native

从稳定提交构建独立 Showcase，ad-hoc 签名及 strict verify 通过。首包实际启动并取得
1600×1000 General 窗口截图；右键任务按钮保持启动0/完成0，主键后为1/1。
Checkbox 有 off→on 记录，但随后未归因导航与 CUA 状态变化提示使该段不作为完整受控链。
用户明确确认没有操作；不能把工具提示写成用户操作，也未据此判定产品缺陷。
后续 fresh AX 读取超时并重置工具上下文，停止该窗口输入。

按用户要求切换 GPT-6.1·轻度后，使用同一冻结代码准备独立 Data Entry 恢复包。
首次只按未启动 bundle ID 绑定返回 Invalid app 是 QA 准备错误，不计产品失败。
纠正为绝对包路径启动后，恢复进程确已启动，但有效 CUA 绑定在7.5742秒返回
`-10005 timeoutReached`（调用上限20秒），没有取得可发送输入的句柄，因此未追加输入或循环重试。
两个自有进程的有界只读采样保留；单次采样不作产品根因结论。Native只报告已取得的部分实际验收。

### Web

独立 Trunk release 构建通过，新 origin 的真实画布操作及截图已归档：

- Button/Checkbox 主次键负例与正例；
- InputNumber已见未确认草稿经Escape+失焦恢复42；
- 正式 Select 同一触发器开→关、不重开；
- List方向只移焦点、Enter确认，Collapse第二标题和Tab第二页键盘操作；
- Light主题保留List选择与Collapse展开；
- Modal背景点击只关闭Modal、不激活背景导航，恢复焦点后Space重开、Escape关闭。

工具批量输入99只出现一个9的现象原样保留，尚未归因，不计多字符输入通过。
该实际取消链不替代自动门中的精确spinner拖动/模型回投断言。特殊不可关闭Modal叠背景、
已编辑Typography禁用和Tree禁用父项的精确例子，仍由真实Scene自动门关闭，未声称12项全部手工覆盖。

### 文档、限制与保留事项

fmt及diff检查通过。本轮9份EUI Markdown使用未改动的仓库检查器helpers定向验证通过。
全库check_docs因两条与846基线完全相同的历史光追文档绝对链接失效而阻断；
没有为此混改光追历史，也不将全库文档门记通过。
UI前端两条指定旧基线仍过滤，34个旧Project创建夹具不在本轮修改范围。
本轮不作全控件所有状态、屏幕阅读器、GPU呈现延迟或听觉验收结论。


## 后续基线收尾

本页原76002代码快照保留的两条UI前端基线和两条历史文档链接，已在后一轮
[UI前端收尾](../../frontend/ui/docs/baseline-closeout-2026-10-27.md)修复。
新的UI frontend完整lib不再过滤两项，全库文档检查也通过；不追溯改写本页旧包和旧日志结果。
