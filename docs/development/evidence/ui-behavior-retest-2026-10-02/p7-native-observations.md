# Cell 复测 P7：已取得证据草稿

整理日期：2026-10-03。本节归档本轮较早独立原生包的真实操作与协议结果；后续构建与完整测试另见主记录。
原生 GUI 结论来自本轮实际界面操作。整体 P7 **未完成**：Mac 锁屏尚未解锁，D/E/G 后续 GUI 与 Color 修复复测仍待进行。

## 1. 隔离范围与构建身份

- 独立应用：`/tmp/cell-retest-native-app-20261002/Cell Editor.app`。
- 独立工程：`/tmp/cell-retest-native-20261002.cell`。
- 独立用户状态：`/tmp/cell-retest-native-user-state-20261002`。
- Bundle ID：`dev.cell.cell-editor.retest1002-fce7`；可执行文件：`cell_editor_desktop`；profile：debug。
- 包元数据来源 HEAD：`0167bce0da384709eb4f6b0384edde306f6edae5`，`source_dirty=true`。不能将本包等同于该提交的干净源码，也不能说它代表整理时较新的 `5d945640` HEAD。
- 包元数据时间：`2026-10-02T15:26:40.636091+00:00`（北京时间 2026-10-02 23:26:40）。
- Cargo 产物签名前 SHA-256：`b752920effbfdfd291bb0f7f2ce4a7fded35a920c4ab9d1e9a900dbe15746b7d`。
- 当前签名后 bundle 可执行文件 SHA-256：`5290e210356096d220591a6523c6820aec9c1fec02c3cf47269e00e82337e063`，214,787,424 字节。
- 当前文件 mtime ns `1790954919899700662` 与协议捕获的 executable build 标识 `cell_editor 0.1.0:214787424:1790954919899700662` 一致。签名前/签名后 hash 的范围不同，不能互换。
- 协议 Bridge SHA-256：`5f3ae580354b1f5a28efd1f03080eb7f0e7f2569d5fefe443ce3c74c41dd9556`，8,137,520 字节；捕获路径 `/tmp/cell-retest-protocol/cell_editor_bridge`。仅此 hash 不能证明 Bridge 与 App 使用完全相同的源码工作副本。

来源：bundle 的 `Contents/Resources/cell-dev-build.json`、`Contents/Info.plist`、协议 `summary.json` 与可执行文件只读 hash/stat。

构建日志显示 debug build 完成（51.58 秒），package 日志显示签名替换及独立 bundle 生成成功；有 10 项 lib warnings。这是构建/打包证据，不替代运行验收。
日志：`/tmp/cell-retest-native-build.log`、`/tmp/cell-retest-native-package.log`。

## 2. 已完成的原生观察

| 范围 | 实际观察 | 证据层/限制 |
| --- | --- | --- |
| A 测试浮窗 | 有限范围遮罩；顶部 Stop/Design/Logic 可操作；窗口移动、收缩及向外 resize 成功 | 原生 GUI 观察；不扩大为所有 DPI/Web 场景已验收 |
| A 输入隔离 | 遮罩底层作者区域不可点击；Esc 不结束测试 | 原生 GUI 观察 |
| C/F 输出分流 | 真正点击 Button 后，Screen 为半透明蓝；Console 当时只有 Session 记录，没有把 Screen-only 变为业务日志 | 原生 GUI 观察；仅证明已观察组合，不能替代全部八组合 |
| C 控制台 | 可选中记录且复制按钮启用；停止后焦点仍保留在控制台。原生剪贴板内容未单独读回验证 | 原生 GUI 观察 |
| B 单次触发 | Logic 内触发事件一次，无浮窗、无新遮罩、无 Dock 改变；Screen 独立保留，运行自动清理 | 原生 GUI 观察；不能扩展为所有宿主/异步预算路径原生已验收 |
| G Color | 原生发现四通道输入高度为 0；最新 CSS 已修复 | **修复待复测**，不能标为视觉通过 |
| D/E/G 后续 | Mac 当前锁屏未解锁，后续 GUI 没完成 | **待执行**，编译/单元测试不能补写为 GUI 通过 |

本稿没有新增截图文件名或假设截图已归档。截图已在本轮对话中查看；此归档不虚构磁盘截图路径。

## 3. 运行实例的已捕获事实

- 项目：`project:01a0fd18-048b-75c0-8eb8-7354bafc7d70`。
- UI 资产：`asset:01a0fd18-05f4-7d83-8b36-ada4c70b08c0`。
- Run：`bprun:01a0fd3d-1ca1-7042-8afe-d1b2a2847fb3`。
- UI Owner：`bpowner:01a0fd3d-1ca4-70c3-b16b-d85f24a31077`，generation 1。
- 捕获观察为 Running；faulted_instances=0、diagnostics=[]、tasks=0、queued_events=0；UI Owner Ready。空闲仍保持运行，不是仅主动执行一次。
- `ui_observe` 捕获显示 interaction_blocked=false，真实 Button 提供 focus/activate，Slider 提供 focus/set_value；均可见、启用。该观察的 Slider 值为初始 0，不能冒充后续 0.812345 的观察。
- fixture 文件给出 Color 节点 `bpnode:01a0fd18-251c-7070-81ab-dc6140f18b54` 与第二 UI `asset:01a0fd18-317a-7040-9f00-2564f93ea704`，只用于定位，不证明 D/E/G 交互通过。

来源：`/tmp/cell-retest-native-run-result.json`、`/tmp/cell-retest-native-ui-observe.json`、`/tmp/cell-retest-native-20261002.fixture.json`。

## 4. 实际协议捕获

来源目录：`/tmp/cell-retest-protocol/native-capture-02`。

- 明确启动实例：`06d20f7f-a157-487b-bd0c-e1bf6e495917`，捕获 PID 78611；可执行文件为上述独立 bundle。
- `summary.json`：protocol_ok=true。
- Unix frame index：48 项，48 项 json_valid=true；MCP frame index：34 项，34 项 json_valid=true。
- Unix 为同 UID Unix socket、version 1 Envelope；MCP 为指定实例 Bridge 的 newline JSON-RPC stdout。
- 正式 Focus 与 SetValue Number `0.812345` 被接受；重新观察数值为 **0.812345027923584**，是控件实际 f32 精度结果；value_changed_expected=true。
- 摘要记录 author_write_performed=false；运行观察记录 author_history_changed=false。本轮观察作者历史未改变。此专项只采集运行/workbench 元数据，不包含完整作者 Cursor/History/bytes 对比，不能单独替代权威正文不变的闭环测试。
- 判断为逐行完整 JSON、协议 envelope、响应 ID 与终态检查。**合法 JSON 字符串中出现业务标记不属于污染**；不按字符串是否出现作误判。
- 业务打印是否实际到达 Console/Screen 须配合 本轮 GUI/输出服务证据；metadata 本身不能证明业务打印发生。

## 5. 10,000 条实际数据与虚拟化

`/tmp/cell-retest-output-stage2.log`：9 passed、0 failed；覆盖服务、显式共享与隔离、并发序号/拒绝统计、背压与错误丢弃、UTF-8 截断、隐藏采集、Console-only 分流和原文复制。

- 10,000 条全部保留，分 **40 批**消费，每批最多 256 条。
- 服务计费的记录结构/UTF-8 负载：**3,060,000 字节**；消费完成后队列计费负载 0。
- 以上不是 OS RSS，不包括全部 allocator、Arc、容器索引及视图额外内存。

`/tmp/cell-retest-logview-metrics.log`：1 passed、0 failed。900×240 视口中的真实 paint 计数：

| 位置/offset | 实际绘制索引区间 | 实际绘制行 | 每记录 Row Widget | 固定 Widget |
| --- | --- | ---: | ---: | ---: |
| 首部 / 0 | 0..12 | 12 | 0 | 3 |
| 中段 / 109882 | 4993..5007 | 14 | 0 | 3 |
| 尾部 / 219764 | 9988..10000 | 12 | 0 | 3 |

- 三处 LogView UTF-8 原文/展示/搜索/序号缓存均为 **286,670 字节**。
- 追加 1,000 条并仍保留最近 10,000 条后，缓存为 **294,000 字节**；没有为每记录新建 Widget。
- 该数字是逻辑文本缓存负载，不包含全部索引、字体 atlas、GPU 内存或 OS RSS。
- 未测 FPS、帧耗时保证、OS RSS 趋势；不能用缓存计数宣称整进程内存或流畅度保证。

配置上界（不是所有最大长消息都可同时满足条数上界的保证）：记录 16,384 条/32 MiB，生产队列 16,384 条/16 MiB，单条正文 16 KiB，单次消费 256 条；满载保留最近数据，淘汰/丢弃/错误丢弃/截断均有计数。
