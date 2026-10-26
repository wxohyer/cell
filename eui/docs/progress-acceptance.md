# Progress 重构验收（2026-10-26）

> 状态：实现、自动门与代表性运行验收已完成。最终 Web 有工具实测，Native 与 Web 键入有用户人工回执。
> UI 前端两条旧失败、工具批量键入异常、QA 包并发静态资源变体分别保留，不扩称全平台或发行验收。
> 自动测试、Native/Web 实际运行与视觉分别验收，不以编译或官方页面访问代替交互证据。

## 基线与证据位置

开始基线为 `45a849660bef4349d104317c4bf649f957a565aa`，工作区干净。
本轮生成物统一位于 `/Volumes/App/codex/eui-progress-20261026`，构建缓存复用
`/Volumes/App/codex/cell-player/target`，使用 Rust `1.99.0`、现有 `Cargo.lock` 与 `--locked`。
环境检查、锁定 metadata、LFS 实体化通过，完整结果见证据根 `logs/environment.json`。

基线 `ProgressBar` 只有范围值和矩形线性绘制，`show_value` 在条内显示百分比；
值变化请求 Layout，构造范围依赖 `f32::clamp` 前提。
声明式已有 min/max/value 与标量 Value 绑定，UI 行为端口保持 Number。
原 Showcase 的 `demo.progress` 仅用于 Slider，尚无独立 Progress 展示矩阵。
这些是开始基线的源码事实；当前能力见[Progress 合同](progress.md)。

## 自动验收结果

所有命令与原始退出码见证据根 `command-results.json` 和 `logs/`，不运行无关的默认大 benchmark。

| 检查 | 已取得结果 | 日志 |
| --- | --- | --- |
| 公开范围/状态/预算/旧 Style | 7 通过 | `progress-focused-font-r3.log` |
| 严格声明式/绑定/纯作者/主题和字体来源 | 8 通过 | `progress-focused-font-r3.log` |
| 实际几何/AA/裁剪/帧/Tooltip/字体 | 14 通过 | `progress-focused-font-r3.log` |
| 原 Progress 数值归一化单测 | 1 通过 | `progress-lib-latest.log` |
| 共享 cell_graphics lib | 62 通过 | `graphics-lib.log` |
| 最终 EUI lib/tests/examples（builtin） | 44 个测试二进制，1276 通过、0 失败、9 忽略 | `eui-full-final.log` |
| eui_components lib | 318 通过 | `components-lib.log` |
| cell_ui_eui / ui_editor lib/tests | 25 个测试二进制，148 通过；另有本轮新增作者命令针对复验 | `author-packages.log` |
| ui_eui 新 Progress 作者边界 | 2 通过 | `progress-author-r1.log` |
| UI Editor 新 Progress 作者合同 | 3 通过 | `progress-author-command-final.log` |
| UI 前端 lib | 201 通过、2 个已复现基线失败、1 忽略 | `ui-frontend-lib.log` |
| 六个共享包 wasm 检查 | 通过 | `wasm.log` |
| 专用 Showcase 按钮/配置/主题与多字符输入 | 5 通过 | `progress-showcase-input-final.log` |

共享图元与调用方门在正式配置/共享渲染完成后执行；字体来源和 Tooltip 主题颜色收口后，
补跑最终 29 项针对回归、原归一化单测。最后两个 20px 展示入口仅改 XML/README，
另补 Showcase 针对回归、最终完整 EUI 功能门并重建 Native/Web 包。未运行无关大 benchmark，
也不从 debug 构建或截图推断性能提升比例。

覆盖 reversed/equal/nonfinite 范围，NaN/Inf 和极值比例，无变化静默，Auto/显式状态，
成功比例可超过主比例，资源预算和非法配置原子拒绝，旧八字段 Copy Style，焦点和只读语义。
几何门包含三形态 0/100、steps 1/256、连续半透明连接无重复覆盖、成功环与主环相邻，
新图元整体拒绝非法/超预算输入、DPR 物理 AA 羽化、裁剪和旧 3000 点 Plot 路径兼容。
Steps 端帽固定规则、圆 gap 按实际直径缩放、默认 6%/最小 3px 线宽、显式百分比、
默认字体 24/15/42 与显式 14、样式删除恢复、Light Tooltip 共享黑底白字均有实际 mesh/glyph 回归。

UI 前端两条失败仍为 `layout_icons_are_specific_and_aliases_keep_their_semantics` 和
`runtime_capacity_rejects_host_write_and_rolls_back_input_without_partial_events`，不能称前端整库全绿。

## 正式作者路径与证据边界

新作者回归沿公开 `UiAuthorCommandPlan::properties_set` → `UiProjectAdapter::apply_action`，
一次请求设置 Progress 的 type/circle、size/small、value/62 与 gradient。
检查原 revision 5、目标完整身份、before/after 5/6 全快照正反 Diff，拒绝迟到旧 revision，
非法批量 `value=10 + steps=257` 不改变已有候选，encode/decode 重开后属性和身份保持。
这是正式领域 reducer/codec 证据，**不是 ProjectSession 保存发布、磁盘持久化或 Editor GUI 门**。
另有 property discovery 的 Text/Null wire 和原 UiGetValue 能力回归；未将能力存在扩称实际 Blueprint VM 执行。

## 实际 Web 运行（按候选窗口区分）

正式 Trunk 使用 `--locked=true`，输出 `web-dist`，localhost 18126 提供原字节。
首个构建因继承 `NO_COLOR=1` 与当前 CLI 布尔格式不兼容而退出；仅改任务环境为 `NO_COLOR=true` 后成功，
原始环境错误保留为 `web-build-initial-env-error.log`，没有升级依赖。

字体/Tooltip 定稿后的候选已重建并实际 reload，Wasm SHA-256
`a7a6ed5890beb990ec11242c7563c07300bbef4d1cba6d2cb1b9ee9552a5334a`，
文件名 `ui_showcase-7df6457543c54230_bg.wasm`；源与产物见 `web-identity-pre-tiny.json`。
浏览器 Canvas 不提供控件 DOM/AX，使用可见截图与坐标操作，没有读写隐藏应用状态。
已实际确认：

- Feedback 路由及 62% 三形态，圆内字体更新为 24px 的可见尺度。
- 完成 100% 后再次加值仍 100%，三者绿色勾；0% 过渡后真正无填充。
- 0→10→20→10、重置 62%，按钮赋值读数和 Progress 事件 0 分开。
- Slider 真拖动到 83%，Slider Change 增加而 Progress 事件仍 0。
- Light/Dark 切换，值、steps/count7、gap16、Dashboard 100°与动效配置保持。
- 圆分段数 5→7 真实输入；间隔通过可见 spinner 达到 16，空隙实际扩大。
- Dashboard 角度 80→100、Start→End→Top→Bottom，主值始终 75%。
- 连续高光实际推进、减少动效后停止，目标 62% 保持；成功段 P30/S100 全绿，渐变与文本位置矩阵可见。

### Web 键入异常单列

工具批量 `typeText("16")` 实际仅出现 1；随后独立键事件时还出现未计划的滚动和其他演示读数变化。
没有把它归因于组件或工具，也没有把 spinner 到 16 冒充键入 16 通过。
独立标准 UiRuntime 回归分别插入整串 16 和分帧 1→6，确认前保持 model/config8、原焦点与圆身份，
Enter 后一次 ValueChanged 到16，两个分支均通过；这不能替代 Web 工具实际输入。
该工具输入现象仍未归因，没有扩大修改共享 Input。随后用户针对同一浏览器页面的
“分段间距改为16并按 Enter”人工问题明确回复：**“可以输入16，间距正确变化”**。
因此真实人工键入验收通过，工具批量键入那条记录仍不计为通过。

截图在工具记录中可见，目前没有已归档 PNG，不把不存在的图片路径当证据。
官方参考事实和版本/截图可用性见[参考记录](progress-reference.md)，不是 Cell 运行证据。

## 最终微型提示与包身份

新增两个真实 20×20 SizeBox/Progress 入口后，Native 与 Trunk 均已增量重建。
最终浏览器实际 reload 资源为 `ui_showcase-935483ebbb1d1295_bg.wasm`，SHA-256：
`d2014edb767d9ac99688ddd177bef50528e0c189037d7afadc626b37ff9c8ac1`。
源码与产物记录为 `web-identity.json`；前一窗口的完整交互仍按上述独立来源保留。

最终 Web 在 Light 下实际悬停 20px Circle，看到黑底白字“60%”，工具截图中可见。
该次纯 hover 的 CDP 调用耗时 86.6 秒，没有把它称作低延迟工具操作，也没有据此推断控件卡顿。
最终 Web 未单独执行微型 Dashboard hover；该共享提示路径由自动回归及 Native 人工确认补充。
没有归档新的 PNG，不能将工具可见截图写成不存在的图片文件。

## Native 与人工回执

最新独立 QA 包为 `native/apps/Cell Progress QA.app`，bundle ID
`dev.cell.eui.progress.qa.20261026`；签名后二进制 SHA-256：
`442c267008052f6be55268f7c84ea628df9af2b5603b01bfe6619e8c2300bc29`。
它通过 `UI_SHOWCASE_PAGE=progress` 正常启动并直接打开 Feedback 的 Progress 区，
PID71320，stderr 为空；轻量应用清单确认 isRunning。构建/进程记录在 `native/identity.json`。

上一任务的完整 AX 读取曾长时间阻塞，本轮未重走该路径，未发送 Native 自动输入。
自动化暂停后，用户对最新包的 Dark/Light、归零/完成/±10%、三种形态、文字/成功标记，
以及 20px 小圆/仪表盘黑底提示，回复原文：**“显示、交互和提示均正常”**。
这是代表性人工 Native 验收，不是自动化点击或截图，也不扩称所有配置组合均已人工检查。

## QA 依赖变体与交付范围

任务开始工作区干净；后续发现另有并发 Reset 图标工作：`icons/README.md`、
`icons/src/builtin.rs`、图标清单及已暂存 `reset.svg`。本轮不修改或提交这组资源，保留原暂存状态。
两份已验证 QA 包构建时包含该并发静态资源；这点经构建记录和包字节复核确认，不能宣称其
依赖字节来自只含 Progress 提交的干净源码树。这些包仅作本次 QA 参考，不作为正式发行产物。

本轮 Progress 运行源码与包记录逐文件对应；其重置按钮使用文字，状态符号由向量路径绘制，
没有引用新增的 Reset 图标。已取得的功能、工具观察和人工回执按这个依赖变体保留。
交付为限定文件的源码、测试与文档提交；不混入并发图标，也不以抹去该资源或重做人工操作掩盖变体。

Web 本轮为实际浏览器运行，Native 为进程启动与人工代表性确认；Windows/Linux 未实际运行。
作者门为领域命令和 codec 重开，未执行 Editor GUI 创作、ProjectSession 正式保存或发行全链。
最终格式、Markdown 链接和 diff 门在收口后再次检查，详细汇总见任务证据根的最终状态记录。
