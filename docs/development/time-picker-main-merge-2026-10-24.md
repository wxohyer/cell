# TimePicker 分支合并 main

## 范围与父提交

用户于 2026-10-24 要求合并到 main。本次从 main 建立独立整合分支，保留 main 为第一父提交，
不改写已验收的功能分支历史。

- main 起点：`a10af058daa286d582aea1f72feebb81813bd8d9`，包含 DatePicker 重构、项目历史压缩及大文档设计。
- 功能分支：`codex/time-picker-refactor`，`9b99e7929e407cf9262a572b753824bbed59bb6f`。
- 共同基线：`52b35d0c42bd0e2e3525482c69ef9641f7930465`。
- 功能侧六个提交：C1–C4 字体后续收尾、TextInput 重构和 TimePicker 重构。
- 整合工作区：`bb2b/Cell`；分支：`codex/merge-time-picker-main-20261024`。
- 生成物：`/Volumes/App/codex/cell-time-picker-merge-main-2026-10-24/`。

冲突解决与静态交叉审查使用 Sol 6.1 High；独立测试和新 Native/Web 短回归使用 Sol 6.1 Low。
本次保留原组件验收的版本边界，合并后的证据单独记录。

## 冲突与兼容核对

三个文本冲突分别为 EUI README、builder 测试和 Showcase README，均保留双方内容。
builder 两侧各 69 项测试，合并后为完整并集 73 项：65 项共有正文相同，main 的 4 项
DatePicker 测试和功能侧 4 项 TimePicker 测试均完整保留。

自动合并的 bindings、builtins、registry、styles、导出和 Showcase 接入经独立交叉审查：

- DatePicker 的 typed Date、当前格式绑定、日期范围、确认与导航行为保留；TextInput 新功能及
  TimePicker 规范 `HH:mm:ss` 绑定和独立草稿保留。DatePicker 默认免确认，TimePicker 默认需确认。
- TimePicker 的精确 Slot 和纯作者校验保留；DatePicker 继续保持 main 的 LegacyIntrinsic，
  没有在合并中顺手开放尚未提供的完整作者布局能力。
- 新 overlay trigger 与 clear 通知使用默认兼容路径；DatePicker 未声明 trigger 时保留原路由。
- DatePicker 实现与自身测试字节等于 main，未重写其导航或输入实现。
- Showcase XML 的 182 个 ID 无重复，双方所有原 ID 和演示模型同步链均保留。
- 两侧 DatePicker / TimePicker 均改用专属属性列表后，旧 `picker_properties` 声明已无使用方，
  本次仅删除该死变量，未改变双方属性列表或校验政策。

Cargo.lock 的 641 个 package 名称、版本、来源和 checksum 与双方一致。
依赖边合并为 main 的 `db → flate2` 与功能侧 `eui_components → input`，没有顺带升级依赖或工具链。

## 文档草稿保全

main 原有两份未提交字体文档分别为 followups 的待审批链接与未跟踪的 closeout plan。
与功能侧正式版本逐段对照后，计划正文一致，差异为已批准/已完成状态和实际收尾记录。
原始字节已备份到生成目录 `main-drafts-before-merge/`，SHA 见
`main-drafts-backup-receipt.json`；更新 main 前另以路径限定的 Git stash 保留，稳定对象为
`2223cfbb57d808f358457b2736c95fa5cbbb25f8`。两份文件分别从 stash 正文和第三父提交读取，
逐字节 SHA 均与备份一致，保存后 main 工作区干净；详情见 `main-drafts-stash-receipt.json`。
正式主线使用已审批/实施版本，避免将旧待审批状态覆盖回去。Git stash 不删除。

## 合并验证

整合代码在验证前冻结，`frozen-merge-before.json` 绑定双方涉及的 134 个路径。
R1 测试索引树为 `ced1cb7ffc2fde637f2a0de7e7c0402f5571ca12`。R2 仅修正 Showcase 的
一个 `cfg(test)` fixture，冻结于 `frozen-merge-r2.json`，索引树为
`3b7009d6c817efb867d3abfc1eb7a4fa3bc04e70`。其余 133 个路径不变，R1 相应门禁继续有效；
R2 重新运行完整 Showcase、重新构建 Native/Web 并做联合交互回归。
同一 bb2b checkout 使用其原有专用构建缓存；不与其他源码树共享 target。

| 门禁 | 实际结果 |
| --- | --- |
| eui 完整测试 | 1146 通过、9 忽略、0 失败 |
| eui_components 完整测试 | 337 通过、0 失败 |
| cell_ui_eui 完整测试 | 4 通过、0 失败 |
| ui_editor 完整测试 | 128 通过、0 失败 |
| ui_editor_frontend 完整测试 | 185 通过、3 项既存失败、1 忽略 |
| ui_showcase R2 完整测试 | 63 通过、1 忽略、0 失败 |
| TimePicker memory-first-authoring 定向测试 | 3 通过，包含 Project Command 保存及冷重开 |
| db 完整测试 | 34 通过、0 失败 |
| 项目历史压缩验收 | 2 通过、1 项真实外部项目验收忽略 |
| Player Plot / 输入 / 生命周期定向回归 | 22 项不同测试全部通过，8 组共执行 24 次 |
| 六包 wasm release check | 通过 |
| R2 Native release / Trunk Web release 构建 | 均通过 |

所有 Cargo 门禁均使用 `--locked --offline --release`，没有变更 lockfile。
Player 使用正式打包函数准备并签名 helper，编译期固定摘要；没有使用运行时路径或摘要覆盖。
项目历史压缩覆盖旧 `CELLOBZ1` 对象、哈希、压缩前后 Head、冷重开及 30 次 Undo/Redo。
两项历史测试沿用 main 的 `/Volumes/App/codex/cell-project-compaction/qa` 下随机临时子目录。

R1 六包命令实际 exit 101，共有四项失败，原始结果保留。新增的一项 Showcase 失败来自
Data Entry 页加入 DatePicker 后增高，旧测试未滚动即点击 y=4138.857，而宿主 clip 底边为 3978，
命中结果为 `None`。R2 仅在该测试中使用正式 `ScrollIntoView`、滚动后的语义 bounds 和精确命中
断言，保留全部模型、lease、零 layout 与取消断言；生产 Slider 和 XML 未修改。修复后的精确
测试及完整 Showcase 均通过。诊断日志及最小补丁分别见生成目录中的
`logs/slider-fixture-diagnostic.log`、`slider-fixture-final.patch` 和 `slider-fixture-report.md`。

frontend 的三项失败为：

- `author_view::tests::layout_icons_are_specific_and_aliases_keep_their_semantics`
- `inspector_rows::tests::inspector_color_modal_uses_global_portal_and_palette_is_inline_in_light_theme`
- `runtime_instance::tests::runtime_capacity_rejects_host_write_and_rolls_back_input_without_partial_events`

这三项与功能分支验收时的全新独立 target 基线同名；基线为 183 通过、3 失败、1 忽略，
合并后为 185 通过、同名 3 失败、1 忽略。未削弱断言或扩展本次合并范围修复。
原始基线来源与摘要见 [TimePicker 验收回执](evidence/time-picker-refactor-2026-10-24.json)。
因此本次不能表述为“六包全绿”。

## Native / Web 联合运行

R2 新包同时加载 DatePicker、TextInput 和 TimePicker，在实际 Data Entry 页完成短回归。
两端 TimePicker 均完成合法 `14:25:36` 输入，显示镜像 `14:25`，规范值保留秒；输入
`15:00:10` 后取消保留原值；closed 清除拖出取消不改变值和计数；closed 完整清除不打开面板；
open pointer 清除只关闭一次。两端普通 TextInput 均实际输入 `smoke`、同步镜像并用 pointer 清空。
Native 还在滚动可见后实际拖动区间 Slider，下限由 20 变为 40，上限 80 与镜像同步。

DatePicker 两端完成合法/非法日期输入及待确认输入取消。Native 实际切换月份并打开
2020–2029 年选择面板，未选择新年份；Web 实际选择 2027 年、11 月和 2 日，候选为
`2027-11-02`，确认前镜像保持原值，取消后恢复。两平台的年选择证据边界分别保留。

一次 Native CUA 操作批次超时、一次 Web 多字符 `typeText` 仅输入首字符的尝试均未计作通过；
恢复后从新读取的状态继续，通过正式输入路径完成验收。Web 使用正式 paste 入口。
Web 运行采集的 warn/error 为空。Native 经 Cmd+Q 正常退出，自有 Web tab 已关闭，
端口 18788 的自有服务器经 Ctrl+C exit 0。截图保留在工具运行证据中，没有虚构本地截图文件。

本次没有重新进行完整组件视觉矩阵、系统中文 IME 或 VoiceOver 验收；组件原有广矩阵的
版本边界仍见 [TimePicker 重构记录](time-picker-refactor.md)。合并验收不替代完整 Editor
项目 GUI 保存重开；memory-first-authoring 回归验证的是正式 Project Command / ProjectSession 路径。

最终父提交、源码摘要、命令原始退出码、运行报告与草稿保存信息见
[合并验收回执](evidence/time-picker-main-merge-2026-10-24.json)。
