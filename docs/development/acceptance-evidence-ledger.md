# 只读验收证据账本（P6-prep1）

[`verify_acceptance_ledger.py`](../../scripts/verify_acceptance_ledger.py) 关联候选、已有构建、
二进制记录、测试执行、真实运行观察与逐门继承，核验声明和原始文件是否一致。
这是[大文档计划](large-document-authoring-implementation-plan.md)的 P6 准备工具；
不是 P6-core、P6-gui 或 P6-final 的完成证明，也不修改作品、项目会话或验收输入。

原[候选输入工具](acceptance-candidate-verifier.md)继续只检查列出的源文件字节与精确名单。
其 `inputsVerified: true`、`testListComplete: true` 不能替代测试执行、实际 CLI、Native
文件、Chrome IndexedDB、GUI、冷开或视觉证据。本工具不执行清单中的任何命令。

## 调用与结果

```bash
PYTHONDONTWRITEBYTECODE=1 python3 scripts/verify_acceptance_ledger.py \
  ledger.json --evidence-root /Volumes/App/codex/task/evidence
```

账本参数和所有文件引用均使用独立提供的 `--evidence-root` 内的相对 POSIX 路径。
不从账本推导读取根，也不根据原 receipt 内的绝对路径自动读取文件。输出仅写 stdout；
需要保存时由调用者重定向到本机生成物目录。Python API 为 `verify(data, evidence_root)`；
返回报告，无效输入抛出 `InvalidInput`。CLI 退出 `0` 表示账本一致性核验完成，退出 `2`
表示结构、类型、路径、预算、SHA 或交叉关系无效；参数错误也返回 `2`。
合法账本中存在 `FAIL / BLOCKED / NOT_RUN` 并不会使工具本身退出失败。

`ledgerVerified` 只说明本次声明与已列文件的一致性。
`reportedStatusCounts`、逐门 `reportedStatus` 和 `requiredTargetGatesAllReportedPass`
保留**原证据报告的验收状态**；即使最后一项为 `true`，也不能提升成独立产品验收。
输出同时保留每个 attempt、继承来源、原 evidence 与 `failureHistory`。
`checkedFiles` 给出本次读取的规范相对路径与实际 SHA，`bytesRead` 记录 JSON/日志等
小文件的实际累计读取字节，`artifactBytesRead` 单列实际二进制读取费用。

## v1 字段合同

版本只接受整数 `1`，布尔版本不接受。对象只允许本节列出的键，必需键不能省略；
缺省没有通过含义。空值仅用于显式没有的执行、继承或实际二进制。

| 层级 | 必需字段 | 含义 |
| --- | --- | --- |
| ledger | `version, title, history_scope, target_candidate, candidates, gates` | `history_scope` 说明历史采样边界；不能认证未披露失败不存在 |
| candidate | `id, source, configuration, build, artifacts` | ID 唯一；源码 revision 仅为声明，不以 HEAD 字符串替代源快照 |
| source | `snapshot, revision, scope` | `snapshot` 引用已有 JSON 对象及 SHA；`scope` 说明列项、未列依赖/资源/生成器等边界 |
| configuration | `target, profile, features, toolchain, record` | 非空文字及去重 features 数组，允许空 features；`record` 关联原配置/构建依据。未知项写明未记录/未复核，不猜测 |
| build | `status, executions, reason` | `PASS/FAIL` 必须有执行；`PASS` 全部 exit0。`BLOCKED/NOT_RUN` 的 executions 必须为空 |
| artifact | `id, recorded_sha256, record, actual_file` | ID 在候选内唯一；`record` 为原 binary metadata JSON，根字段 `path` 与 `sha256` 必须匹配声明；`actual_file` 可为 null |
| gate | `id, claim_type, platform, backend, scenario, scope, required, attempts` | 唯一门固定断言类型、平台、真实后端/测试后端、场景和范围；`required` 必须为布尔 |
| attempt | `id, candidate, mode, status, reason, evidence, inheritance, failure_receipts` | ID 全账本唯一，候选必须已登记，数组顺序为原尝试顺序；原失败不能用最后 PASS 改写 |
| evidence | `kind, executions, observations, assertion, reviewer, test_names` | kind 必须与 gate 的 claim_type 相同；保留具体断言与人工复核责任，不解释任意表达式 |

每个文件引用严格为 `{"path": "relative/file", "sha256": "64位小写SHA256"}`。
源码 snapshot/configuration record 是原声明的字节绑定，不重新推导构建闭包，不认证配置
与真实编译器输入相同。审阅者仍需检查源/配置覆盖是否足以支撑该门。

二进制原记录中的绝对 `path` 是历史数据。执行必须在 argv 中精确引用所选候选 artifact
的该路径；它不是隐式文件读取权限，也不证明那个进程当时加载了这些字节。
提供 `actual_file` 时，其声明 SHA 必须等于原记录 SHA，并重新读取其根内实际文件。
不提供时仍可保存历史证据，但该 artifact 的 `bytesVerified` 为 false；候选只有所有已列
artifact 均核字节、且列表非空时，`artifactBytesVerified` 才为 true。历史文件被覆盖或已不在时，
不能把 metadata-only 继承称为“最终二进制全测”。

## 执行收据与类型

每条 execution 具有 `command, exit_code, receipt, logs, artifact`：command 为原 argv
字符串数组，exit_code 只能为整数，logs 为非空文件引用数组。artifact 为候选内 ID，
输入/构建命令可为 null；测试、runtime 和 GUI 的每条执行必须关联 artifact。
相同 argv token 合法。命令仅作字节一致性比较，不启动 shell、Cargo、测试或应用。

receipt 只支持两种固定形式，没有字段表达式、脚本或任意历史 JSON 映射：

```json
{"format": "combined", "file": {"path": "run.receipt.json", "sha256": "..."}}
```

原 combined JSON 必须明确使用 `argv` 数组和 `exit` 整数，或 `command` 数组和
`exit_code` 整数，不能混用两组键。其余原 metadata 保持原意义。以下 split 用于已有
CLI 独立 argv/父进程 exit 记录：

```json
{
  "format": "split",
  "argv_file": {"path": "serve.argv.json", "sha256": "..."},
  "exit_file": {"path": "owned-host-exit.json", "sha256": "..."}
}
```

原 argv_file 是 JSON 数组，exit_file 为整数或具有整数 `exit` 的 JSON 对象。
工具逐值比较 command/exit，但不凭文件名证明 split 两文件属于同一进程；运行观察仍需
保留 PID/原候选/项目/CID/父 wait 等关联依据，人工审阅其来源。

| claim_type | 对 PASS 的最低一致性要求 | 不可替代的范围 |
| --- | --- | --- |
| `inputs` | kind 相同、原命令/exit0/日志 | 只表示输入核验，不填功能或运行列 |
| `build` | kind 相同、原命令/exit0/日志 | 编译不等于测试或真实后端 |
| `test` | 同候选 artifact，非空精确 test_names，每名出现在含 `--exact` 的 argv 中；原日志有对应 `test NAME ... ok` 及非零 success summary；拒绝失败行 | v1 仅支持这种 libtest 日志；其它框架需要明确后续合同，不能用名单替代 |
| `runtime` | 同候选 artifact、原执行 exit0/日志、非空 observations、具体 assertion/reviewer | observations 保留实际 CLI/后端/项目/冷开 oracle；工具不替人工证明实际后端 |
| `gui` | 与 runtime 相同，但独立 GUI 门及观察 | Input、Draft、可见交互和视觉不能由无窗口或 IDB 测试代替 |

非 test 的 test_names 必须为空。`FAIL` 可对应 exit0：例如脚本命令成功但后续 oracle 断言失败，
不能把它正规化为 PASS。`inputsVerified` 等汇总文件没有本合同要求的执行收据，不能直接
充当测试或 runtime execution；kind 不符、缺 artifact、缺原 test 成功行/观察也会拒绝。
这些规则限制声明混淆，不是对造假的收据签名认证。

## 尝试、失败与继承

status 仅接受 `PASS / FAIL / BLOCKED / NOT_RUN`。mode 与状态分开：

- `executed`：只接受 PASS 或 FAIL，evidence 必须完整，inheritance 为 null。
- `recorded`：只用于旧 FAIL 报告，failure_receipts 非空，evidence/inheritance 为 null。
  它保留缺少完整 execution 的原失败，不补造 argv 或 exit。多个失败阶段各保留 attempt。
- `pending`：只接受 BLOCKED 或 NOT_RUN，evidence/inheritance 为 null，并写明 reason。
- `inherited`：只接受 PASS，不新增 execution；引用同 gate 较早的 **executed PASS**，
  不能跨 gate、不能继承继承项、不能继承 FAIL，也不能把同候选伪装成跨候选复核。

继承对象必须具有 `from_attempt, from_candidate, delta_paths, impact, reason, reviewer,
review, replacement_gates, uncovered_axes`。原候选必须与所引执行完全相同；delta_paths
是非空规范仓库相对路径数组，review 引用实际影响审查文件。replacement_gates 只可引用
已登记门，可为空；uncovered_axes 显式列未覆盖轴，也可为空。因为继承限定同一 gate，
claim/platform/backend/scenario/scope 保持原范围。若断言范围改变，必须建立新 gate，
由新执行或明确待验记录承担，不能复制旧 PASS。

每门对 target_candidate 的结果取该候选最后一个 attempt；没有 target attempt 时为 NOT_RUN。
输出仍保留所有旧候选执行、原失败、继承来源与观察引用。工具无法发现账本作者主动删掉的
旧失败，因此必须声明 history_scope，并通过原始证据目录和审阅流程核对历史完整性。

## 历史 C2–C5 的首批导入

首片采用少量真实样本，原文件复制到任务 evidence root 后逐项绑定 SHA，并保留原路径到
复制路径的 import map；不重写旧 receipt、不执行 receipt 的命令。可审计的三个门为：

1. 原 core-scope-r8 physical-only 授权 exact 执行，及按 source-scope-resume 向 r11 的逐门继承。
2. 原 r11 actual Native save verify Future 的 exact 执行，与第一门的继承证据分列。
3. 原 CLI 最终包两次新 PID 冷开/正常退出的恢复报告，保留此前原 FAIL 文件、旧 PID unknown
   及被迫 exit -9 的父进程事实；不把 forced exit 记成正常关闭。

旧 `functional-ledger-20.json` 的“13 继承 + 7 个 r11 实跑”继续定义其历史范围。
三个门样本只导入其中各一项功能门及独立 CLI 恢复，不能冒称 20 门迁移完成、20 门均由同一
最终 binary 重跑、真实 IDB 新验收或当前 P6 源码通过。仅有原 binary metadata 的历史 artifact
明确保持 bytesVerified=false。GUI、视觉、完整 P6-core/P6-gui 和当前候选运行均另列待验。

## 只读、安全与资源边界

读取根必须是规范绝对真实目录，不含软链接组件。所有引用拒绝绝对路径、`..`、`.`、
空组件、反斜线、控制字符、越界软链接、非普通文件与缺失文件；根内软链接解析后仍在根内
才允许。本工具解析的 JSON（ledger、source snapshot、执行 receipt、artifact metadata）
拒绝重复键、NaN/Infinity 及 `1e999` 等非有限溢出；账本对象还拒绝未知字段及错误类型。
observation、configuration record、review 等不透明引用只核原始字节 SHA，不解释其内容语义，
也不按文件名猜测 JSON。数组最多 4096 项。
文本文件单次最多 16 MiB，整个调用的账本与小文件读取共用 256 MiB 实际累计额度；
重复读取仍计费，读取前收紧至剩余额度。显式实际 artifact 通过流式 SHA 读取，单文件
最多 1 GiB，累计最多 2 GiB，实际字节单列，不把二进制装入 JSON 文本内存。

同路径多次读取若字节改变会拒绝；路径解析、stat 和 open 并非文件系统快照或完整 TOCTOU
防护，核验后文件也可能改变。工具不认证收据作者、签名、运行时文件不变、源到二进制来源、
未列构建闭包、真实后端和观察真实性。它提供可审计的引用与一致性约束，不自称这些事实已认证。

工具自身回归由独立 QA 编写和执行：

```bash
PYTHONDONTWRITEBYTECODE=1 \
python3 scripts/test_verify_acceptance_ledger.py -v
```

回归、真实历史导入核验、当前产品执行和视觉状态分别报告；合法 fixture 只是工具测试输入，
不得作为 Cell 产品运行证据。


## 当前 A0-2 证据的导入边界与后续采集

A0-2 产品能力已按[原交付记录](p4-exact-saved-read-job.md)完成限定19项去重功能门，
独立提交为 `9ce1a26e`。本次账本导入只抽样5个证据关联门；不重跑原产品命令，不把
19项功能结果升级为P6-core、GUI或final通过。原始收据、成功日志、首红、来源指纹和
最终提交映射按字节复制到 `/Volumes/App/codex/cell-p6-current-ledger-20261029/`，
导入映射逐项保留原路径、复制路径和SHA。

这些原回执存在明确的v1关联缺口：部分只有binary/name/sha256/exit_code，缺完整原argv；
部分汇总使用argv与exit_code混合键或根数组；原artifact记录的键为binary而非path。
它们仍是原人工复核和功能交付的证据，不能据此补造符合v1的过去执行。5门的账本关联
维持BLOCKED，保留抽样的4个recorded FAIL：Web历史creation context误判、旧create夹具
阻塞、format库存漂移和P5 holder闭集漏项。早期编译夹具错误等保留原文件，并未逐条
转成attempt；4不是全部失败总数。没有executed/inherited PASS，不认证最终binary字节。

后续执行应在启动时直接采集标准数据；无需修改原validator，也不为迁移账本重跑已绿门：

1. 原命令使用argv数组，无shell拼接；预先确定cwd、输出目录、精确测试名及候选source
   snapshot。将argv原值与cwd保存在新文件；构建配置、toolchain和feature另作绑定。
2. stdout/stderr直接写新日志，等待原子进程的实际退出值；combined收据原生写
   `{"argv": [...], "exit": 0}`，或原生写command/exit_code一组。exit取实际wait结果，
   不能填预期值；中断、未取得退出或启动失败分别保留事实，不补成功、不自动重试writer。
3. artifact metadata原生记录path和sha256，并关联该次执行；另记录实际文件是否仍在及
   是否重新核字节。旧文件已被覆盖时保持actual_file=null，不能借相同路径继承新字节。
4. 原收据及日志完成后才做SHA引用、逐门scope与影响继承；正常退出、测试成功行、真实
   后端观察和GUI分别记账。命令退出0而oracle失败仍记FAIL，未知结果沿原CID/plan恢复。

这些要求是后续证据采集配方，不是新执行器、过去回执转换器或产品通过证明。

独立Sol低档QA仅运行既有validator一次，exit0、ledgerVerified=true：6候选/5门均保持
BLOCKED，4个抽样历史FAIL、无executed/inherited PASS，artifactBytesRead=0。validator实际
读取24个唯一文件，累计4,471,962字节；另独立复核136份复制文件共12,371,965字节与
import-map匹配，145份冻结输入前后相同。收据位于同任务根qa/；未运行原产品命令，
未重跑未变更的13项validator回归。结构验证通过不解除上述证据关联缺口。
