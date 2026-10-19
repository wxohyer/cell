# Cell Editor CLI

`cell_editor_cli` 是 Cell Editor 的独立命令行 package。已完成的 C1 范围为连接正在运行的
Editor，查询它已有的项目会话，并读取已有 operation 的回执。实现、测试与实际运行状态见
[阶段记录](../../docs/development/cell-editor-cli-progress.md)。

两种模式的完整目标和后续前置见[阶段计划 V2](../../docs/development/cell-editor-cli-plan.md)。
C1 尚未开放独立项目会话、作者修改、保存、历史修改、MCP 或运行控制。
CLI 复用 `cell_editor::automation` 的 Request、实例发现和传输；原 GUI/Bridge/MCP 的行为保持。
当前依赖会包含 Editor 的 GUI/渲染依赖，但执行本阶段查询不会启动 Editor 窗口或另开项目。

## 构建与连接

使用仓库锁定工具链和依赖；可控构建输出放在约定目录：

```bash
cargo build --locked -p cell_editor_cli --target-dir /Volumes/App/codex/Cell-editor-cli/c1/target
/Volumes/App/codex/Cell-editor-cli/c1/target/debug/cell_editor_cli --help
/Volumes/App/codex/Cell-editor-cli/c1/target/debug/cell_editor_cli --json instances
```

以下例子中的 `cell_editor_cli` 指上述可执行文件；安装到 PATH 后可直接使用该名称。
先通过 `instances` 获取实际启动身份，再明确选择目标：

```bash
cell_editor_cli --instance INSTANCE_ID --json attach
cell_editor_cli --instance INSTANCE_ID --json project info
cell_editor_cli --instance INSTANCE_ID --json capabilities
```

只有一个可用实例时可省略 `--instance`；没有实例或存在多个实例时返回明确错误。
实例选择沿用 Bridge 的启动身份校验，不把 PID、项目路径或旧实例 ID 当作有效连接。
当前连接传输依赖 Native Unix 平台；缺少该传输的平台返回不支持。`--help` 和 `--version`
不连接 Host。

## C1 命令

| 命令 | 请求与结果 |
| --- | --- |
| `instances` | 发现已有 Editor 实例 |
| `attach` | 确认连接与 Host 身份 |
| `project info` | 复用原 `state` 查询，观察当前项目/编辑器状态 |
| `capabilities` | 返回 Host 的原能力与 schema 声明 |
| `asset list` | JSON 输入 `{"query": ...}`，使用原 Catalog 请求 |
| `document query` | JSON 输入 `{"query": ...}`，使用原领域查询 |
| `document discover` | JSON 输入 `{"query": ...}`，使用原领域能力发现 |
| `project entrypoint` | JSON 输入 `{"query": ...}`，使用原入口查询；`entrypoint` 是同义入口 |
| `operation get OPERATION_ID` | 单次读取原 operation，不自动等待或 ack |
| `operation wait OPERATION_ID` | 在给定期限内等待原 operation，不重发原请求 |
| `request` | 接收原 typed Request JSON，仍受 C1 白名单限制 |

`capabilities` 描述的是连接 Host 的能力，其中可能包括写入和运行工具。
C1 的可执行集合只包含 `Attach`、`State`、`Capabilities`、`Catalog`、`Query`、`Discover`、
`Entrypoint`、`Operation`；Host 声明某项能力不代表此阶段 CLI 已开放它。
权限仍由原 Host/Session 决定，查询结果不会绕过当前项目权限。
raw Request 的未知 method/不合法 schema 返回输入错误（退出码 2）；符合原 schema 但超出
C1 白名单的请求返回当前阶段不支持（退出码 5），两者均在实例选择和连接前拒绝。

输入命令从 stdin 读取 JSON，或用 `--file PATH` 读取文件；`--file -` 显式选择 stdin。
参数和值使用独立参数（例如 `--instance ID`），`--json` 和 `--instance` 可放在命令前后。
输入上限为 4 MiB；本地语法、大小、嵌套深度、重复键、未知字段和类型不匹配返回输入错误
（退出码 2）。嵌套对象的未知字段同样拒绝，字段合同复用原 Request codec；Host 执行查询时
返回的资源预算耗尽仍是该查询的确定失败（退出码 1）。`asset list`、`document query/discover` 与
`project entrypoint` 的 body 使用原 `{ "query": ... }` 结构，不附加 `method`；`request`
使用包含 `method` 的完整 Request，不是包含 grant/instance 的传输 Envelope。
领域参数和完整身份以 `capabilities` 返回的 schema 及
[自动化接口](../cell_editor/docs/automation.md)为准。

例如，通过 raw Request 读取同一个状态：

```bash
printf '%s\n' '{"method":"state"}' | cell_editor_cli --instance INSTANCE_ID --json request
cell_editor_cli --instance INSTANCE_ID --json document query --file /Volumes/App/codex/Cell-editor-cli/c1/requests/query.json
cell_editor_cli --instance INSTANCE_ID --json operation get OPERATION_ID
cell_editor_cli --instance INSTANCE_ID --json operation wait OPERATION_ID --timeout-ms 30000
```

`prepare/apply`、Save、Undo/Redo、项目打开/创建、运行/视图控制、operation ack，以及完整 MCP
均在连接前由阶段白名单拒绝；raw `request` 无法绕过该限制。`--project`、`--session` 和
`session serve` 和 `headless` 属于后续阶段，C1 明确返回不支持，不隐式创建或接管会话。

## 等待、输出与退出码

可异步完成的查询默认等待其原 operation，默认和最大期限均为 30,000 ms。
`--timeout-ms` 接受 0..30,000；0 表示不追加等待时间。`--no-wait` 仅用于输入型查询或
`request`，收到 Pending 即返回原 operation。`operation get` 固定单次查询；
`operation wait` 显式等待，不接受 `--no-wait`。
`--timeout-ms` 仅用于输入型命令或 `operation wait`，不能与 `--no-wait` 同时指定。

期限结束保留 Pending/Unknown 和原 operation ID，返回退出码 7；CLI 不自动 ack、重放请求
或把“已交接”当作查询完成。后续使用 `operation get/wait` 查询同一 ID。
等待中断连、Host 回执无效或返回其它 operation 时保留原 operation 身份并报告结果未确定，
不能将连接错误当作原操作确定失败。

脚本应使用 `--json`。stdout 只输出一个既有 `cell.automation_cli_reply` v1 JSON 信封，
`value` 保留原结果或类型化错误；诊断写 stderr。其外层形状如下：

```json
{
  "schema_id": "cell.automation_cli_reply",
  "schema_version": 1,
  "value": {}
}
```

| 退出码 | 含义 |
| --- | --- |
| 0 | 确定成功 |
| 1 | 其他确定失败 |
| 2 | 参数、输入或 schema 错误 |
| 3 | 权限不足或只读拒绝 |
| 4 | 冲突或租约问题 |
| 5 | 当前阶段/平台/Host 不支持 |
| 6 | 实例发现、选择或连接失败 |
| 7 | Pending 或结果尚未确定 |

## 验证与后续边界

C1 需同时验证参数/输入预算/白名单、真实 binary 的 stdout/退出码、同一 GUI 的 Bridge 对照、
原 operation 等待与断连行为，以及查询前后作者状态不变。实际结果和限制写入
[阶段记录](../../docs/development/cell-editor-cli-progress.md)，不以本 README 的命令示例代替验收。

C2 的严格作者 context 与分类准入、C3 独立只读、C4 可写会话/保存/恢复尚属后续工作。
`.cellapp` 发布与作者运行复用已有 Publish/Player；已发布包仍使用
[`cell`](../cell/README.md) 的检查和运行入口。配方渲染仍遵守
[专用 CLI](../cell_editor/docs/render-recipe-cli.md)的 GPU、预算和输出合同。
