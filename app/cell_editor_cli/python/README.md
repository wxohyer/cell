# Cell Editor Agent Python companion

这是仅用 Python 标准库的薄客户端，直接运行明确指定的 `cell_editor_cli`。它不持有作品正文、
Project Command reducer、作者历史、发布或运行权限。GUI、Headless 与独立只读查询仍走
同一 CLI / ProjectSession。Python 3.9+；发行平台与 CLI 一样为 macOS/Linux。

客户端不启动常驻 Host。先按 [CLI README](../README.md) 显式启动 GUI 或
`session serve --project ... --write`，再用原 instance/session ID 创建客户端。
所有本机示例输出放 `/Volumes/App/codex/Cell-editor-cli/agent/` 下的任务目录。

```python
from cell_editor_agent import Client, Target

client = Client('/absolute/managed-cli/bin/cell_editor_cli',
                Target(session='original-host-startup-uuid'))
result = client.query({
    'asset': 'asset:original-uuid',
    'projection': {'properties': ['ui.text'], 'max_bytes': 65536},
    'pagination': {'max_pages': 16, 'max_total_bytes': 4194304},
})
result.require_success().require_complete()
for node in result.query_nodes(require_complete=True):
    print(node['reference'], node.get('properties', {}))
# 整份原结果仍在 result.envelope / value / stdout / stderr / returncode。
# 对每个已完整消费的原 operation，才显式 release_operation(..., consumed=True)。
```

`Target` 只选 `session`、`instance`、`project` 之一；独立 project 查询再明确 source
`author|saved`。没有目标时仅做离线 contract / workflow validate / explain，不自动发现或
切换 Host。Client 的环境配置可指向受控 automation/user-state 目录；stdout 只由 CLI 的
相应输出协议产生，stderr 单独保留诊断。

`contract/capabilities/schema/query/plan/apply/cancel/save/request/get_operation/wait_operation`
对应原入口；`workflow_*` 保留原聚合成功前缀与未派发步骤；`observe/check` 保留 A4 游标、
丢事件、完整原读取和独立任务判定。SDK 不重新推导 effect、health 或 durability，也不按文本
去重。`query_pages/query_nodes` 只读取 CLI 已有有界分页结果，覆盖不完整时不能认定唯一。

单结果 `cell.agent_reply` v1 与 `cell.automation_cli_reply` v1 聚合分别验证；serve 的 JSONL
生命周期流不属于此一次调用 API。非零 CLI 退出仍返回完整 Result；`require_success` 是显式
调用方决定，`require_complete` 与任务成功分别处理。读入旧文件只用于显式审阅，不是新的
Host 授权、进程退出证明或可以自动 ACK 的收据。

`as_record()` 的 stdin 是提供给子进程适配层的原输入，不证明已发送或 Host 已接受；原 argv
使用逐项 base64 保持本机路径字节。导入 record 校验原 stdout/envelope/exit 与记录的一致性，
但仍不能将文件声称的进程状态当作当前 Host 证明。

默认 watchdog 360 秒、stdout 128 MiB、stderr 1 MiB，输入遵守原 4 MiB 请求限制。
重复 JSON key、NaN/Infinity、坏 UTF-8、错 header/version/enum、stdout 污染和截断会拒绝。
本机预算超限或 watchdog 到期只终止本次 CLI 子进程，保留已读原始字节并标为交付未定；
没有 operation ID 也不能推断请求未发送。SDK 从不重试作者写、自动 ACK、补权限、Save、
Undo 或 Stop，不终止独立 Host。已知 effect 与完整正文交付始终分开。通用 `request/batch` 保留调用方
显式声明的原协议 ACK；`release(..., consumed=True)` 的消费护栏只属于便利接口，不是新的
Host 权限边界，实际授权始终由原 Host 校验。

## 三个配方

配方是调用示例，完整原回执文件需保留供审阅与显式消费。单次读取/plan 输出 `Result.as_record()`；多个显式动作输出 record 数组。每项保留原 envelope、
进程状态、本地失败、base64 输入/输出/诊断及截断标志，原协议内容不改。新增判断失败写
stderr，已取得前缀和本地交付证据仍归档；不是伪造 Host 回执。所有输入仍由 CLI typed codec 和当前 Host 校验。

1. [read_project.py](recipes/read_project.py)：给原 asset 和属性 projection，直接使用 CLI 的
   `pagination` 返回字段、coverage 与 continuation。它不会把一页成功改写成全局完成。
2. [edit_property.py](recipes/edit_property.py)：`plan --input edit.json` 只准备原候选，输出包含完整原 reply 的 record，供外部查看 review；外部审阅后再 `apply-reviewed --reviewed-plan original-plan.json`，显式确认一次
   原事务并保存。关闭 writer 后用 `--project ... read-saved --query ...` 新进程冷读，核对原
   project/asset/target/属性以及保存版本。计划 TTL 或基线失效时重新读取并审阅，不更换 context。
3. [check_run.py](recipes/check_run.py)：显式 reviewed plan → apply → save，读取正式 status 并
   与原作者 cursor/项目/Session 和 Save PR 精确对照后 checked Start，再做 exact Run 检查。
   中途对一个只读 Observe 使用 `--no-wait`，保留原 operation，由 `workflow recover` 只读
   对账（固定 exit 7 / continuation_allowed:false）；后续 check 是调用方明确声明的独立读。
   原操作已经完成时不称“实际 Pending”；正文未知无 ID 时停止，不重发。只有明确
   `--stop-after-check` 才发送 Stop。检查结果不宣称声音、画质或像素验证。

```bash
python3 recipes/read_project.py --cli /absolute/managed-cli/bin/cell_editor_cli --session HOST --query /Volumes/App/codex/Cell-editor-cli/agent/query.json
python3 recipes/edit_property.py --cli /absolute/managed-cli/bin/cell_editor_cli --session HOST plan --input /Volumes/App/codex/Cell-editor-cli/agent/edit.json
python3 recipes/edit_property.py --cli /absolute/managed-cli/bin/cell_editor_cli --session HOST apply-reviewed --reviewed-plan /Volumes/App/codex/Cell-editor-cli/agent/reviewed-plan.json
python3 recipes/edit_property.py --cli /absolute/managed-cli/bin/cell_editor_cli --project /Volumes/App/codex/Cell-editor-cli/agent/Example.cell read-saved --query /Volumes/App/codex/Cell-editor-cli/agent/query.json
python3 recipes/check_run.py --cli /absolute/managed-cli/bin/cell_editor_cli --session HOST --reviewed-plan /Volumes/App/codex/Cell-editor-cli/agent/reviewed-plan.json --checks /Volumes/App/codex/Cell-editor-cli/agent/checks.json --stop-after-check
```

## 伴随发行与验证

CLI 使用原 C7 managed installer，其 bin/helper/manifest 布局及 update 校验保持原合同。
Python companion 独立发行，显式连接已安装 CLI，不向严格 managed 根目录塞入额外文件：

```bash
python3 -B scripts/package_cell_editor_agent_sdk.py --output /Volumes/App/codex/Cell-editor-cli/agent/sdk.tar.gz
```

归档固定包含 module、本 README 与三个 recipes，拒绝 symlink 源、超大文件和覆盖现有输出；
报告 archive SHA/bytes。解包到单独目录后可移走源码/禁用 Cargo PATH 实际运行。
`test_cell_editor_agent.py` 验证协议、预算和故障保留；仓库脚本
`test_package_cell_editor_agent_sdk.py` 验证固定内容、可复现 archive 和 no-clobber。
实际安装/GUI/Headless 证据及限制见 [Agent 阶段记录](../../../docs/development/cell-editor-cli-agent-progress.md)。
TypeScript 和新增 MCP 映射按已批准计划留待具体消费方，不在此客户端内复制执行器。
