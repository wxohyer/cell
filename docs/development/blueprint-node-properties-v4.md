# 普通蓝图节点属性编辑第四版

起始基线：`cb2e7972d814e72ac4062668597237dde5d278e8`，2026-10-29。
接续[第三版界面闭环](blueprint-ui-workflow-v3.md)，决策见
[ADR-0048](../adr/0048-blueprint-node-properties.md)。

## 范围与作者路径

接通默认 Reference 项目普通独立 Inline Blueprint 的常量和节点参数编辑。
复用现有 Inspector 字段 schema、控件、租约与 Draft；确认后走同一个
`blueprint.property_set` Project Command、领域校验和 ProjectSession 事务。
位置仍走移动命令；没有新增 GUI 独占写入、保存或 Undo/Redo 通道。

不改变引脚的字段复用稀疏 NodeDelta；动态参数复用有界可逆拓扑增量，冻结原请求，
从前像重放核对唯一允许的后像。新 Pin 确定性派生，原有 Pin、连线和展示变化进入
同一事务。原正文 schema、4 MiB Delta 和 8 MiB 正反 Diff 预算保持。

支持的现有字段包括：

- 通用名称、启用状态及常量 Bool／Integer／Float／Text／Object／Vector／Color／Duration。
- PrintString 的文本、屏显、日志、颜色、持续时间和 key；FormatText 的参数数量。
- 当前声明及类型来源允许的 symbol、receiver event、Host 签名、转换类型、比较方式，
  以及集合类型、数量、字段、变体和循环体引用。参数选择复用严格的当前上下文校验，
  不新增声明本身的写能力；缺失有效选项时沿原 schema 禁止选择。
- 已有合法 LibraryCall 的输入／参数覆盖与对象绑定继续使用成熟的稀疏字段路径，
  保留精确导入、字段和绑定身份；不开放创建、升级或错误模式等其它操作。

独立 Library 资产、Shared、UI／Scene 内嵌行为、声明及图组织等其它 producer 不随
本版开放。`normal_project_ready` 仍为 false。

## 修复的交互与恢复问题

- 普通 Float／Vector 的字段比较原本使用浮点 `PartialEq`，会把 `+0` 与 `-0`
  当作同值。现在 Inspector、行内编辑和回执匹配均精确比较当前字段，保留作者字节；
  Library override 既有符号零归一规则单独保留。
- Inspector 的文字、选择、结构化值与重置入口统一核对完整单选集合。切成多选后，
  迟到事件不能只修改 primary 节点；只读、Busy、旧租约沿原边界拒绝。
- 参数新增 Pin 原本随机分配，不满足正式命令重新准备和冷恢复的精确一致性。
  现在在正式 reducer 内按原请求、完整目标、作者 revision 和槽位派生；独立临时
  Editor API 保留原本的身份分配用途。
- 普通属性同值的临时证明限定 standalone Program，不能改变 Library／embedded
  既有增量解释。持久准入拒绝临时 `property_noop`，不能把它写入历史后再重放。
- 属性开通后，底部能力摘要明确将“属性”列为可用。第三版的异步 Unsupported
  回归改用仍未支持的克隆，保留原 Pending、失败归属、作者状态及后续恢复断言。
- Native 与生产 UI 自动化共同发现：能力查询完成后的 quiet 回执只刷新画布和
  Palette，Inspector 属性行会持续停在查询期间的只读状态。现在同一只读回执局部
  同步属性行，不全量读取作者正文；新增回归验证连续第二次编辑及未提交文字、光标、
  控件身份和原租约在能力刷新时保持。

## 验收记录

自动化负责人使用 GPT-6.1 Sol 轻度；ComputerUse 使用 Terra 高。
所有运行生成物位于 `/Volumes/App/codex/blueprint-property-v4-2026-10-29`，
Native 构建缓存复用 `/Volumes/App/codex/cell-runtime/native-target`。

独立源码审查已完成，未发现剩余阻断。自动化与 Native 按以下实际结果分列；
没有把编译或源码存在计作运行通过。

### 默认生产项目自动化

`app-v4-final-five-tests.log`：`cargo test --locked -p cell_editor --lib reference_property_v4`
5/5 通过，正式默认 Product Provider 创建 Reference 项目，核对实际 HEAD 和作者游标。

- 常量、普通参数和 comparison：确认一次 cursor，非法类型／数量、旧修订和只读拒绝
  后精确保留先前成功作者状态；Undo/Redo、SaveAll、全新 Controller 冷开和继续编辑。
- Format 参数扩缩：保留存活和输出 Pin，移除退休参数的关联边，Undo/Redo 恢复精确图。
- 真实 Inspector：Draft 零作者写入、取消、一次确认、同字段 GUI 与无窗口命令全文
  等价、画布实际 mesh 更新、项目历史、双冷开及继续保存。全局历史先移焦画布，
  不把 TextInput 的局部 Undo 当作作品 Undo。
- 同一布尔节点连续两次修改，无需重选即可恢复可编辑属性行；锁定 Native 发现的
  quiet 能力刷新缺陷。

### 领域与前端回归

`domain-lib-final-tests.log`：领域库 122 通过、0 失败，显式排除已在前两版确认的
`retained_function_preparation_failure_returns_original_run_without_accepting_author_state`
旧失败 1 项。新增参数测试核对正式完整 reducer 的正反 Diff、重新准备的相同 Pin、
精确 Undo/Redo／冷继续、篡改与非法拒绝、Print 稀疏字段及 no-op。

本轮初次测试保留原始失败日志：生产 UI 持续只读已按上述真实缺陷修复；域 no-op
新 fixture 误把 Float 默认 1 当作 0，已修正前态；新前端 Enter helper 漏发释放边沿，
已补正式 KeyState release，保留无效输入后修正及一次提交的原断言。没有为合成时序
错误修改生产输入规则。

最终补充的 `domain-property-final-seven.log` 7/7 通过，包含既有组暴露 Pin 的缩参
清理／Undo 和独立 Library 原同值 Delta 合同；不把补充测试计入先前 122 项总数。
`frontend-lib-fixed-tests.log` 完整前端 314 通过、0 失败、2 个既有 ignored，显式排除
已确认的 `ui_color_modal_channels_have_visible_bounds_and_accept_routed_pointer_focus`
旧失败 1 项。7 项第四版窄回归包含无效输入修正、Enter 释放、符号零、单选／只读／
Busy 和能力刷新保留聚焦 Draft。没有降低原断言或新增忽略项。

同最终 App 测试二进制的前版回归：V1 节点 5/5、V2 连线 6/6、V3 界面 11/11
通过，分别见 `app-v1-regression.log`、`app-v2-regression.log`、
`app-v3-regression.log`。`wasm-final-check.log` 的
`cargo check --locked -p blueprint_editor -p blueprint_editor_frontend -p cell_editor --target wasm32-unknown-unknown`
通过；本轮没有执行真实 Web 浏览器交互。

### Native 候选

官方 `scripts/package_macos_app.py` 构建并签名
`apps/Cell Editor.app`，Bundle ID 为 `dev.cell.blueprint.propertyv4.20261029`。
首包主程序 SHA-256 为 `6099e19694138c6a94b59adc862e93a10e7be881b7ef7cf0001c235fd230500d`。
首包发现 Inspector 持续只读，不计该缺陷流程通过；正常退出后才更新。

修包主程序 SHA-256 为
`d1a0c4d9509b182772ed70eabe70203709fc3f2b58f434fdf8db5d648dd22055`，包含 helper
的 strict codesign 检查通过。首包实际项目保存后在修包冷开恢复：Print 文本、
两个输出开关、4.5 秒、key 和 Format 参数 3 均与保存结果一致。该候选已实际验证
同一节点连续修改开关后 Inspector 保持可编辑；持续只读问题已消失。

Native 实际输入 Draft 后 Esc 恢复，确认文字生效；持续时间 `-1` 显示红框及
“字段格式无效，未修改文档”，Esc 恢复先前值。确认 5.25 后紧接 Cmd+S，正常退出
再次冷开恢复文本和开关／数值，继续改为 `After reopen` 并显式保存。
Float 实际修改为 3.25，在画布焦点下点击顶栏 Undo 恢复 1，Redo 恢复 3.25，
保持所选节点。Integer 42、String `Cell V4`、Bool off 均由 GUI 设置；Format 参数
1→3 显示三个输入，3→2 显示两个输入并显式保存。截图 `native-format-three.png`。

验收中途出现图变化，经正式命令记录核对并由用户确认是其人工操作，随后明确授权
继续自动验收。未回滚这些人工修改，后续字段验收基于该已保存图继续。
正式只读 Startup 冷开为 7 节点／1 连线：Float 3.25、Integer 42、String `Cell V4`、
Bool off 和 Format 参数 2 均恢复。尝试向浮点字段输入 99 没有变化；画布明确显示
“当前项目只读，无法修改蓝图”，保存、撤销和添加禁用。截图
`native-readonly-final.png`，正常 Cmd+Q 后按精确包路径检查没有进程。

只读启动候选 SHA-256 为
`89c4356c3a8f3a03dd5cf07b30f8ec30ff282714c8131e1074bff508d1ccdc3a`。
随后官方脚本恢复可写 Startup 和受控 automation-write，最终包 SHA-256 为
`6cb4fabd0a8f813e5fe2a4f76ec9f07d238d4a57849b541ca2700a9715730cfd`。
两次 strict codesign 均通过。包哈希变化包含 Startup Info.plist 的签名变化、已签名
helper 的 SHA 及其编入主程序的校验常量；不能仅凭 signed Mach-O 哈希推断源码变化。
`native-readonly-build-metadata.json`、`native-writable-final-build-metadata.json`
和源码指纹记录保留实际构建身份，最终 Rust 源码与已通过自动门逐项一致。

最终 `6cb4fabd…` 包实际完成 Float 3.25→6.75，Return 后立即 Cmd+S；Clean 后
正常退出，同一包冷开恢复 7 节点／1 连线、Clean 和 Float 6.75。截图
`native-final-cold.png` 已由主代理目视核对。再次 Cmd+Q，按精确主程序路径检查
无残留进程。最终包保留该 QA 项目的可写 Startup，未更改用户全局配置。

Native 未操作 comparison／Host Select 的具体选项，带连线或组暴露 Pin 的 Format
缩参也未实测；这些领域规则由上列自动回归核对，不以自动化冒充 Native。
非法数值在屏幕观察到红框，详细说明在 AX Help 可见，未观察到屏幕文字说明。

项目为 `BlueprintPropertyV4QA.cell`。Native 所见 Dirty 自动变 Clean 已由实际项目
对象中的正式 `save`／“自动保存项目”请求与已发布提交链核实：默认空闲 5 秒保存，
历史策略为 Preserve。证据 `logs/native-autosave-observation.json`，不是仅清 UI 标志，
也不会确认仍在输入的 Draft。

### 已有函数库节点的证据边界

已有 LibraryCall 的字段规则保留原成熟实现，领域回归覆盖输入覆盖、冷编码、
Undo、重置与无变化证明。独立 QA 曾尝试在默认 Reference 项目通过正式
`begin_import`／`seal_import` 构造已有合法 LibraryCall 的验收前态；该路径在
`begin_import` 返回 `Internal: unknown field format, expected schema_version/...`，
尚未到属性执行。原始错误保留于任务日志，本版不扩展 R4F 导入能力、不手改项目
存储构造假前态。该项默认 Reference 完整 Session／Native 端到端未计通过，
也不以领域 fixture 替代。普通常量与内置节点参数的正式默认项目验收单独记录。

## 最终门禁与交付边界

| 门禁 | 实际结果 |
| --- | --- |
| V4 正式默认项目／GUI 与 Command／历史／双冷开 | 5/5 通过 |
| V1／V2／V3 相关回归 | 5/5、6/6、11/11 通过 |
| 领域完整库及最后补充 | 122 通过，显式旧项排除 1；补充属性 7/7 通过 |
| 前端完整库 | 314 通过、2 个既有 ignored、显式旧项排除 1 |
| Native 代表性常量、Print 参数、Format 数量、历史、保存冷开与继续编辑 | 通过；按候选实际范围分列 |
| Native 正式只读、最终可写包关键编辑／保存冷开／正常退出 | 通过 |
| wasm 三包编译 | 通过；真实浏览器交互未执行 |
| 格式、文档链接、依赖边界、差异检查 | 全部通过；文档 967 篇，日志保存在任务 logs |

本版只完成普通独立 Blueprint 的节点属性阶段，不等同于全工作区全量测试、R4F
导入、其它领域作者能力或完整正常项目验收。`normal_project_ready` 保持 false。
