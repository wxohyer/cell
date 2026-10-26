# Inspector 对齐分段控件验收（2026-10-26）

本轮把 `AlignmentStripWidget` 收敛为 EUI `SegmentedControl` 的薄适配器，
通用绘制、命中、焦点、键盘、取消、主题、动画和语义均由基础控件处理。
保留 `AlignmentStrip` 声明式标签、`AlignmentChoice`、轴配置和原来的
`SelectionChanged(Text)` 提交协议；作品仍走原 `SetSlots` 与 Project Command。

## 基线与产物

- 源码基线：`cd5ed4e816bdcecde0efd7a06394811dc082a71c`，分支 `cell_app`。
- 证据根：`/Volumes/App/codex/alignment-segmented-20261026`。
- 独立项目：`native/AlignmentQA.cell`；原颜色 QA、R2、R3 项目均未覆盖或关闭。
- 最终应用：`native/apps/Cell Editor.app`，bundle ID
  `dev.cell.inspector.alignment.qa.20261026`。
- 签名后可执行 SHA-256：
  `98b2831fdec3de7d5ff4faea49953b469002eca770fbf4414923dcdd6ba1a8a1`。
- 构建源码逐文件 hash、dirty diff、签名信息和首次进程见 `native/identity.json`；
  同包冷开身份见 `native/cold-identity.json`。后续滚动条测试修正不改变此包运行逻辑。

## 自动验证

命令使用仓库 Rust `1.99.0`、现有 `Cargo.lock`、`--locked`，构建缓存统一为
`/Volumes/App/codex/cell-player/target`。环境检查确认 LFS `failures=[]`。

| 检查 | 本轮结果 | 原始日志（证据根相对路径） |
| --- | --- | --- |
| EUI 受控集成回归 | 5 通过 | `logs/segmented-controlled.log` |
| EUI 分段控件既有单测 | 30 通过 | `logs/segmented-lib.log` |
| EUI 分段声明式回归 | 6 通过，启用 `cell_icons/builtin` | `logs/segmented-declarative-builtin.log` |
| 对齐适配器回归 | 6 通过 | `logs/adapter-six-final.log` |
| Inspector 属性行回归 | 62 通过 | `logs/inspector-rows-final.log` |
| 组合控件完整 lib | 318 通过 | `logs/components-final-lib-r2.log` |
| EUI 完整 lib | 1007 通过、7 忽略 | `logs/eui-final-lib.log` |
| UI 前端完整 lib | 201 通过、2 个基线失败、1 忽略 | `logs/ui-final-lib.log` |
| 无窗口 Slot 身份/Revision 合同 | 1 通过 | `logs/slot-command-contract.log` |
| wasm32 | `eui_components` 与 `ui_editor_frontend` 检查通过 | `logs/wasm.log` |

新回归覆盖受控选择被拒绝后的重试、宿主确认才高亮、混合值 `None`、无效 ID、
稳定 ID 重排/删除/追加、非受控默认邻项回退、同值投影保留按压、禁用/切轴取消，
以及默认 `Selection { index, StableId }` 输出兼容。
适配器检查图标与轴映射、四个稳定语义选项、真实语义 Activate、方向键选择和 Escape 取消，
并验证动画稳定后同值投影为零 layout、复用同一个 mesh。

`alignment_real_pointer_routes_one_frozen_slot_intent_and_rejection_keeps_author_value`
通过真实保留场景的指针按下/释放产生原 Text 动作，检查一次 `SetSlots`、冻结 revision 7、
目标身份与完整 Slot，拒绝后投影仍为原 Start，且刷新不自动重发请求。
原领域 `layout_transaction_projects_every_slot_and_requires_revision_and_identity`
验证无窗口 `ui.layout_set`、正反 Diff、提交校验、缺 revision/错 kind 拒绝与原字节保持。
本轮未另外执行同基线 CLI/GUI 完整 Diff 逐字段 A/B 矩阵。

UI 前端两条失败与之前已精确复现的基线一致：
`layout_icons_are_specific_and_aliases_keep_their_semantics`（ColorPicker 图标）和
`runtime_capacity_rejects_host_write_and_rolls_back_input_without_partial_events`。
因此不声称 UI 前端整库全绿。

首次额外键盘测试把 End 键误当作选择键；保留失败日志
`logs/adapter-keyboard-final.log`，按现有基础控件合同改为 ArrowRight → Center 后通过。
生产代码未为此添加键位分支。声明式测试首次遗漏 builtin 图标 feature 的编译错误保留在
`logs/segmented-declarative.log`，补正确 feature 后通过。

组合控件首轮完整 lib 有 316 通过、2 条滚动条回归失败；在首提交
`cd5ed4e8` 的精确归档基线中复现同样两条失败，原始日志为
`logs/components-cd5-baseline-scrollbar.log`。原因是旧测试坐标沿用 overlay 轨道，
且初始主题覆盖了测试提前设置的 overlay 配置。只修改两条测试，在首次主题应用后
分别设置 overlay/gutter，验证实际模式及真实 scrollbar capture，保留资源 drag 与零 layout
原断言。最终两条过滤 2 通过（`logs/components-scrollbar-final.log`），
随后完整组合控件 lib 318 通过；无生产源码修改，未更换上述 Native 包。
中间仅改坐标的失败也保留在 `logs/components-scrollbar-fixed.log`。

最终 `cargo fmt --all -- --check`、`python3 scripts/check_docs.py`（915 Markdown）
与 `git diff --check` 均通过。

## 实际 Native 闭环

最终包首次 PID `22755`，以配置项目路径直接打开独立 QA。通过真实 GUI 双击
`Alignment Inspector` 并选择蓝色按钮 `alignment_target`，初始 Slot 为 Start/Start。
两轴八个图标均完整呈现，选中表面与标准 Segmented 外观一致。

| 实际操作 | 作者游标 seq / 发布 Revision | 正式 Slot 结果 |
| --- | --- | --- |
| 点击水平终点 | 1 / 3 | End / Start |
| 点击垂直居中 | 2 / 4 | End / Center |
| 点击撤销 | 3 / 5 | End / Start |
| 点击重做 | 4 / 6 | End / Center |
| 重复点击居中并保存 | 仍 4 / 6 | End / Center |
| 打开颜色弹层后 Escape | 仍 4 / 6 | End / Center |

每步由独立 CLI 只读保存正式 `session status` 与 `document query`，文件为
`native/gui-horizontal-end-*`、`gui-end-center-*`、`gui-undo-*`、`gui-redo-*`、
`gui-same-value-save-*`、`gui-color-escape-*`。结果均为 `fully_published=true`。
截图为 `screenshots/alignment-before.png` 与 `alignment-end-center.png`。

真实 Cmd-Q 后确认旧 PID 已退出；同一签名包、同一项目冷启动 PID `24544`。
新作者 epoch 为 `projectedit:01a17711-8183-75c2-954d-2d8ada907aed`、seq 0、PR6，
完整身份与 End/Center Slot 保持，`fully_published=true`。
重新双击资产并选择原按钮，GUI 两轴高亮分别为终点/居中。
证据见 `native/gui-cold-reopen-*` 和 `screenshots/alignment-cold-reopen.png`。
随后仅点击“适应画幅”至 95.5%，完整按钮在右端/垂直居中可见；
作者仍 seq 0/PR6，证据 `native/gui-cold-fit-*` 与 `screenshots/alignment-cold-fit.png`。
应用保留在此状态供人工检查。

## 同包颜色布局补验与限制

在上述最终包的独立 QA 项目展开外观并滚动至末行，实际看见完整
`rgb(22, 119, 255)`，来源与“源/重置”位于第二行，末行和右侧控件未被滚动条遮挡。
背景弹层紧邻字段、越过滚动内容裁剪，直接显示色板；顶部无额外清空按钮及标题空白。
RGB 输入为 22/119/255、alpha100。只读弹层 Escape 后作者游标不变。
截图为 `screenshots/final-color-rows.png` 与 `final-color-popup.png`。
这是同包追加视觉证据，未改写上一轮 R3 未验收的历史事实；原 R2 的
Alpha/token/none/reset/save/冷开证据继续独立保留。

Web 本轮只完成共享代码 wasm 编译检查，未进行浏览器实际交互。
混合值、受控拒绝、键盘取消和性能门由自动回归覆盖；本次 Native 手动闭环采用单按钮两轴。
CUA 绑定首次实际耗时超过配置的 30 秒；后续调用正常。CUA 文件权限不能直接写证据根，
截图经工作区瞬时暂存后立即移入上述统一生成物目录，暂存文件未纳入提交。
