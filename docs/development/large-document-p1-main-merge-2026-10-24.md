# 大文档 P0/P1 合入 main 的验证记录

## 来源与边界

本次将 `codex/large-document-p1` 的 `e7124484` 合入 `main`，合并前主分支为
`55cb42a5`，共同基线为 `e2bb9cbd`。来源包括 P0 `ee81cc35`、P1 `2e1443ee`
与读取侧观测 `e7124484` 三个提交。唯一文本冲突在 `scripts/workspace-policy.json`，
保留 `eui_components -> input (dev)` 和可选 `cell_editor -> cell_perf` 两条独立依赖说明。

原阶段结论见 [P1 阶段记录](large-document-p1-progress.md)、
[独立 QA](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/large-document-p1/qa-summary.md) 与
[读取侧观测](read-amplification-acceptance-2026-10-24.md)。原冻结证据未改写，
本次整合树与原冻结来源分别记录，不能将原包的 Native/Web 验收冒充本轮 GUI 验收。

## 合并后回归修正

- P1 UI 增量属性和局部 CSS 校验复用已有 `bypass_attribute_for`，允许 TextInput、
  TimePicker、Switch 的尺寸枚举，其他控件的外部几何仍被拒绝。注册控件解析错误继续
  返回与完整 Adapter 相同的 `AdapterFailure`，不改形状、身份、旧值等协议拒绝的语义。
- Pan/Wire 缓存不再依赖升级已释放的显示图 Weak 来比较几何；保留有界纯几何快照，
  精确比较实际节点、连接、分组和路由。标量交付复用未变几何，真实移动仍失效，不保活整图。
- 移除生成的 Visibility 包装时保留 Grid/UniformGrid 父边的 `row`、`column`，
  隐藏节点的真实来源、原单元格与百分比尺寸不变。
- 三处 Blueprint 旧测试改用实际独占 display 和正式快照入口；输入测试分别核未绘制准入
  拒绝及 UiRuntime 内容事件前 CPU 预绘后的单次合法拖动，作者身份和零副作用断言保留。

新增回归包括尺寸属性 typed/full 完整正反 Diff、字节与 inverse 对照，真实项目显式迁移、
批量一次确认、Undo/Redo、非法输入原子拒绝及保存重开；过期图来源的缓存复用与真实移动
失效；Grid/UniformGrid 在普通作者、P1 作者和 runtime 三路径的父单元格及来源几何。

## 验证与证据

本轮生成物根为 `/Volumes/App/codex/cell-merge-large-document-p1-2026-10-24/`。
`final-source.json` 记录最终源文件 SHA-256；全部构建使用锁定工具链及 `--locked`，
环境与 LFS 检查通过。日志、原失败与复跑结果均保留，不覆盖原分支 QA。

- 静态门：文档、依赖政策、格式基线、格式政策回归、Rust fmt、diff 检查。
- Project/Storage/db 及 Blueprint 受影响回归分包执行；涉及 SIGKILL 子进程的 harness
  统计不当成唯一用例数，ignored 子入口或显式真实项目测试不计通过。
- Blueprint 前端最终 296 库测试与 21 组织画布测试通过，2 项 ignored。
- UI/Player 最终受影响 all-targets 回归通过；UI Editor 库 103 passed、2 ignored，
  UI 前端库 190 passed、1 ignored、3 显式排除，其他 integration/Player harness
  结果见 `logs/ui-player-final.log`。尺寸专项 3/3，既有布局会话 11/11。
- App 最终通过正式带签名 helper 的 Native 测试入口，P1 定向 8/8；最终 App
  wasm32（含 `read-scale-benchmark`）check 通过。CLI 格式计划/只读查询/终态 proof 的 P1 定向 3/3 通过。

复用的 Web 缓存曾导致 `CLOCK` 常量缺失，源码实际已有常量；仅清理专用 target 中
`cell_icons` 的产物后复跑成功，没有为缓存问题修改源码。

## 未通过与未覆盖

本次完整 UI 前端回归发现以下三项，已用实际测试二进制逐条独立重现，不是并行计数污染：

1. `layout_icons_are_specific_and_aliases_keep_their_semantics`：ColorPicker 未映射专属图标，
   主分支 `HEAD` 的映射函数已有同样缺项。
2. `inspector_color_modal_uses_global_portal_and_palette_is_inline_in_light_theme`：测试要求
   调色板至少 280 宽，当前默认弹层宽为 258；相关实现与合并前 `main` 一致。
3. `runtime_capacity_rejects_host_write_and_rolls_back_input_without_partial_events`：未触发
   测试预期的容量错误；本用例的 runtime、EUI 输入及测试源码路径未由 P1 修改。

后两项的具体产品根因没有在本轮扩展定位；未重建原 `main` 进行完整二进制 A/B，
因此只记录为既有或疑似基线失败。最终 UI/Player 回归显式排除这三例，其余回归单列结果，
不声称全库测试全绿，也不将三项计为通过。

本轮没有重新打包或执行 GUI/听觉/视觉验收，没有重跑 4,800 个读取观测样本。
P2–P6、5k/10k 正式容量、增量持久化和 GC 不在此次合并实现范围内；原 P1 的安全子集、
全文保存成本和已记录的平台限制继续保留。
