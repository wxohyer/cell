# Stage 8 Web GUI 验收（2026-09-28）

范围：2030 工作区的真实 Chrome WebGPU 页面；独立 origin
`http://127.0.0.1:18882/`，浏览器会话 `🧪 Cell Stage8 Web`。
未操作 `wcr.cell`、用户已有浏览器项目或原生应用。所有作品操作均经 GUI；
未改作者 JSON、未写入或注入 IndexedDB，也未使用浏览器脚本调用编辑器内部状态。
浏览器只读检查读取 DOM 中的 `modulepreload` URL，并通过 CDP 读取焦点元数据与
Canvas 事件监听器类型；未读取输入正文、未注入或包裹 handler，也未设置 Debugger 断点。

## 服务命令与构建

从 `app/cell_editor` 执行：

```bash
NO_COLOR=false trunk serve --locked --skip-version-check \
  --address 127.0.0.1 --port 18882 --disable-address-lookup \
  --no-autoreload --dist /private/tmp/cell-editor-stage8-web-dist
```

`Trunk.toml` 也设置 `locked = true`。第一次以 `--offline` 尝试，Rust WASM 编译通过，
Trunk 后续步骤因缺少 `wasm-bindgen 0.2.128` CLI 而失败：
`couldn't find application wasm-bindgen (version: 0.2.128), unable to download in offline mode`。
随后使用与锁文件一致的官方工具完成在线构建；未更改工具链或依赖版本。
重启的离线流程仍报上述工具发现错误，最终服务采用此处列出的 `--locked` 命令。

首轮浏览器加载 `cell_editor-eb37a8af05d9708e.js`。
A2 Palette 修复后重建并手动刷新，加载 `cell_editor-c5d0440349af918e.js`。
后者验证时 Git HEAD 为 `73cad589`，包含本轮未提交源码。
Clipboard 窄修后加载 `cell_editor-6197df8359fdd65d.js`，最后保存重开时加载
`cell_editor-50555128506a85f8.js`（HEAD `e564b5df`，包含当时未提交源码）。

## GUI 过程和证据

1. 文件菜单“创建项目”，项目名 `Stage8_Web_UI_20260928`；项目列表初始为空。
   正式创建出的 ProjectId 为 `project:01a0e7c1-6d05-7133-8120-5a6b7b1453f1`。
2. 正式快捷键 `Ctrl+Alt+U` 创建并打开 `New UI.eui`。首轮 TextInput 卡片单击没有创建；
   对已聚焦卡片按 Enter 可创建。该失败与后续修复复核分开记录。
3. 通过层级选中 TextInput，在 Inspector 逐项确认：宽 280px、高 48px、统一边距 40、
   占位文字 `Stage8 password`、密码遮罩“是”、字号 20、背景 `#233E58`。
4. 文件菜单“保存项目”完成后显示 `UI · Revision 10 · 已保存`，文档页签去掉 dirty 标记。
5. 切换预览，用键盘输入假 QA 字符 `q`、`a`、`2`、`x`、`测`，显示五个遮罩圆点。
   作者文本字段仍为空，版本仍为 10、状态仍为已保存。此处没有真实账号或密码。
6. 刷新页面，从正式项目对话框重开同一 ProjectId，再打开 `New UI.eui`。
   字段、样式、TextInput 层级和版本 10 均保留；预览运行输入未变成作者默认文本。
7. 新包内依次筛选 `TextInput` → `Label` → `Button` → 清空筛选，各卡片单击一次。
   层级依次只增加 `textinput_2`、`label`、`button`、`label_2`，版本从 10 到 14。
   最终为 root 与五个子节点，无 Enter 补激活或重复创建；Ctrl+S 保存后版本 15、已保存。
8. Clipboard 窄修后重开同一 ProjectId，预览原密码框粘贴合成文本 `QA!2026测试`，
   立即显示九个遮罩点（九个 grapheme），状态仍为 Revision 15、已保存；作者文本为空。
9. 在 Inspector 将字号 20 改为 22，按 Enter 确认后显示 Revision 16、未保存。
   经 Ctrl+S 和菜单“保存项目”返回已保存，随后正式刷新重开同一项目/文档；
   六节点、280×48px、边距 40、密码“是”、字号 22、背景色和空作者文本均保留。
   重开初始画面显示 Revision 17、已保存，预览运行文本重新显示占位文字。
10. 在最后重开包中再次用 GUI 粘贴完整合成文本，立即显示九个遮罩点；
    同屏作者文本仍为空，文档页签没有 dirty 标记。

| 截图 | 说明 |
| --- | --- |
| [首次画面](01-first-frame.png) | 实际 WebGPU Workbench，项目服务就绪 |
| [项目名称](02-project-name.png) | GUI 创建独立 QA 项目 |
| [首轮卡片点击](03-old-pointer-no-create.png) | 旧包单击未创建，保留失败证据，文件名不表示通过 |
| [Enter 创建路径](04-filtered-card-enter.png) | 旧包键盘进入正式创建回执 |
| [密码配置提交](05-password-configuration.png) | 提交过程，最终值须以回执后的截图为准 |
| [已保存配置](06-project-saved-styles.png) | 密码“是”、字号 20、背景色及 Revision 10 已保存 |
| [首轮预览粘贴](07-old-preview-paste-no-insert.png) | 粘贴尝试未插入；文件名不表示遮罩通过 |
| [键盘遮罩](08-runtime-mask-keys.png) | 五个遮罩字符，作者版本与保存状态不变 |
| [重开项目列表](09-reopen-project-list.png) | 同一 ProjectId 从持久项目列表恢复 |
| [重开字段与样式](10-reopened-configuration-styles.png) | 保存后刷新重开，字段与视觉配置保留 |
| [新包鼠标创建](11-mouse-palette-four-creates-saved.png) | 四次单击各新增一次，六个总节点，Revision 15 已保存 |
| [A2 后预览粘贴](12-latest-preview-paste-not-inserted.png) | c5 包仍未插入，属于 Clipboard 修复前失败；warn/error 为空不代表通过 |
| [同焦点单键](13-latest-preview-single-key-focus.png) | 原密码框输入 x 立即出现一个遮罩点，排除未聚焦/遮挡 |
| [标准粘贴](14-latest-preview-standard-paste.png) | 修复前合成剪贴板值后 Ctrl+V/Cmd+V 仍只有原来的一个点 |
| [修复后完整粘贴](15-fixed-preview-inline-paste.png) | 6197 包九个遮罩点，Revision 15 已保存 |
| [修复后样式保存](16-fixed-style-save.png) | 字号 22、背景色、空作者文本与保存回执 |
| [修复后重开布局](17-fixed-reopen-layout.png) | 同项目重开，280×48px、边距 40 和六节点保留 |
| [修复后重开样式](18-fixed-reopen-author-styles.png) | 密码配置、字号 22、背景色和空作者文本保留 |
| [重开后预览粘贴](19-reopened-preview-paste.png) | 5055 包九个遮罩点，同屏作者文本为空 |

## 当前限制

- Chrome 的 AX/DOM 树仅暴露 Canvas image，未提供内部控件索引；此轮 GUI 操作使用实际截图坐标。
  未把 Web 的语义/外部 MCP 传输记为已验收。
- `typeText` 整串在 Canvas 项目名称框只出现首字；GUI `paste` 在项目名称、组件搜索和 Inspector
  字段中可完整输入。修复后 GUI paste 完整多字符输入已通过；未把此结果扩大为
  所有输入法组合、浏览器版本或剪贴板出口都通过。
- 版本和 dirty 证据来自真实应用显示及刷新重开；未直接读取底层作者存储来替代 GUI 保存验收。
- `trunk-initial.log` 保存初轮实际编译输出；最终输出保存为 `trunk-final.log`。

## Clipboard 修复前的分辨证据（历史失败）

- 新包原密码框可见 bounds 为 x=351–631、y=103–151；新增普通 TextInput/Label/Button 位于
  y=63–95，没有覆盖该原框。重新 click(482,128) 后 pressKey(x) 立即出现一个遮罩点。
- Browser clipboard 显式写入合成假文本，布尔比较 `readText()==合成文本` 为 true，
  不输出剪贴板正文；同一焦点的 Ctrl+V 与 macOS Cmd+V 均未增加遮罩。写入后重新点击原框
  再 Cmd+V 也未增加。作者仍为 Revision 15、已保存。
- 只读 CDP 焦点元数据返回 `{focused:true, tag:"CANVAS", id:""}`。
  `DOMDebugger.getEventListeners(canvas)` 显示 paste/copy/cut listener 均存在，
  `capture=false`、`passive=false`。这只证明注册存在，不证明 ClipboardEvent 真实送达。
- 当时源码已经有 Preview 平台请求收集、clipboard context/completion 路由、
  `UiCommandEvent` text 转发和 inner UiScene seeded payload 路径。源码存在不等于此 GUI 链路通过。
  该失败随后由正式 Host/Input 回归及窄修复闭环，不用 listener 注册存在替代验收。
- 未短暂停 JS，未更改 handler，未向作者存储注入状态；按主代理要求保留当前假字段用于后续复核。

## Clipboard 修复与最终结果

修复在 `frontend/ui/src/author_view.rs`：临时零尺寸 arrange 不再重绑定 runtime viewport
或清空焦点；实际 Host/Canvas 焦点驱动 inner UiScene 的 Key/Text/IME/Command activation。
主代理交付六项 Clipboard 回归均通过；此报告的 GUI 结论另由 6197 包及重开后的 5055 包验证。

两次真实 GUI 完整 paste 均立即显示九个遮罩点。第一次修复复核的 Revision 15/已保存保持不变；
后续作者字号修改、SaveAll、刷新重开保留所有确认内容，运行输入未成为作者默认文本。
旧失败截图继续保留用于追溯，12–14 不能作为当前失败证据。

早先连续保存的状态数存在一个单独观察：字号确认后 Revision 16，Ctrl+S 后又按菜单保存，
截图 16 显示 Revision 18 已保存；刷新重开初始显示 Revision 17 已保存。作者内容与样式完整保留。
该数值差异已交主代理审查，原观察不构成 clean SaveAll 根因结论。

## 无作者修改 SaveAll 的独立 GUI 复核

5055 包冷重开后的文档为 Revision 17、已保存。保持作者属性不变，仅在预览保留合成输入。
从文件菜单点击“保存项目”一次，返回“保存项目 · 无变化”（截图 21），
随后刷新，从同一项目对话框打开同一 ProjectId，再打开 New UI.eui。
冷重开为 Revision 17、已保存（截图 22），六节点与样式保留。
本次未复现早先显示 18/重开 17 的观察，不据此给出产品缺陷或 clean no-op 原因结论。

- [保存前状态](20-clean-save-before.png)：文档无 dirty，作者文本为空；Footer 为资源已打开提示。
- [无变化回执](21-clean-save-no-changes.png)：正式单次菜单 SaveAll 返回无变化。
- [冷重开版本](22-clean-save-reopen.png)：Revision 17、已保存，作品保留。

独立 Core 浏览器测试由主代理的 routing 验证执行；其 origin 与此 GUI QA 项目隔离。
Trunk 的工具缓存为 `~/Library/Caches/dev.trunkrs.trunk/wasm-bindgen-0.2.128/wasm-bindgen`，
该目录未包含 wasm-bindgen-test-runner。没有安装或升级工具/依赖以完成此 GUI 复核。

## 独立 Web Core 单例的实际浏览器结果

独立 origin `http://127.0.0.1:18889/` 加载锁定 wasm-bindgen 0.2.128 生成的测试模块，
由官方 WasmBindgenTestContext.run 执行唯一单例
`clean_save_all_receipts_equal_web_kernel_head_and_cold_reopen`。
真实 Chrome 最终输出为 1 passed、0 failed、0 ignored、0 filtered out（0.27s），
harness 返回 RESULT: PASS；未接触 18882 GUI QA 项目。

首次运行因页面缺少官方 runtime extern `__wbg_test_invoke` 而 ReferenceError；
routing 验证仅补测试 harness 的 JS 运行桥，未改 Rust 测试或 wasm 模块。
该 setup 失败与随后 Project 单例通过分别保留证据，不记为产品断言失败。

- [首次 setup 输出](no-op-harness-first-output.txt) / [截图](23-no-op-harness-glue-error.png)
- [最终官方输出](no-op-harness-final-output.txt) / [通过截图](24-no-op-web-pass.png)
