# 只读候选输入核验

[`verify_acceptance_candidate.py`](../../scripts/verify_acceptance_candidate.py) 读取已有
`source-frozen.json`，核对明确列出的文件字节与可选测试名单。它是
[大文档实施计划](large-document-authoring-implementation-plan.md) P6 的独立前置工具；
工具交付与 `inputsVerified: true` 均不代表 P6 产品完成。

## 输入与运行

```bash
PYTHONDONTWRITEBYTECODE=1 python3 scripts/verify_acceptance_candidate.py \
  /Volumes/App/codex/task/source-frozen.json \
  --workspace /Volumes/App/worktrees/candidate/Cell
```

清单沿用已有字段：`workspace` 为绝对目录，`sources_sha256` 与
`protected_manifest_toolchain_sha256` 为必需的非空
“workspace 相对 POSIX 路径 → 小写 64 位 SHA256”对象。
`tool_source_sha256` 可省略，缺省时明确报告 `toolSourceCoverage: "not-listed"` 且
工具文件核验数为 `0`，不表示工具源已核；若存在则必须为同形状的非空对象，否则拒绝。
工具仅核验列出的输入，不会替清单生成或补齐工具范围。
已有无版本清单可读取；显式 `version` 仅接受整数 `1`，未知版本、布尔值版本及
未经支持的 `schema_version` 拒绝。其他历史元数据保留其原意义，不作为本工具判断依据。

调用者独立提供的 `--workspace` 必须与清单路径一致。根目录须为规范绝对路径且不含
软链接组件；源码路径不得绝对化、包含 `..`、`.`、空组件、反斜线或控制字符。
解析后的文件须仍在该根目录内且为普通文件，软链接越界、目录、缺失文件、重复 JSON
键、非有限 JSON 数值、错误类型和错误 SHA 均拒绝。内部软链接只有解析后仍在根内才可读取。

可选 `artifacts_sha256` 同样是非空路径到 SHA 对象，用于核实际二进制字节。必须同时
由调用者提供 `--artifact-root /Volumes/App/codex/task/candidate`；键可以是此根内的
规范绝对路径或相对路径，仍拒绝 `..` 和软链接逃逸。根只授予读取范围，不运行二进制，
哈希吻合不证明该二进制由指定源码构建。未提供二进制清单时不报告二进制已核。

## 测试名单

可选 `expected_tests` 为预先审查的非空精确名称数组。使用
`--test-list /Volumes/App/codex/task/tests.list.txt` 提供已有的 libtest `--list` stdout；
本工具不运行 Cargo、测试或任何清单中的命令，不捕获、刷新预期名单。

```text
module::save: test
module::undo: test

2 tests, 0 benchmarks
```

名单必须名称与数量完全相等，顺序可不同。每次仅接受一个 binary 的 stdout，必须恰有
一个吻合的 summary，summary 后仅可有空行；前后拼接其他 binary 的零用例或非空名单均拒绝。
零用例、缺 summary、重复名称、benchmark、执行结果日志或 Cargo stderr 混入均拒绝。
多个测试二进制可能有同名测试，须分别提供清单与 stdout 核验。`expected_tests` 与
`--test-list` 必须成对提供；一方缺失不会被当作已核。16 MiB 以上 JSON 或 stdout 拒绝。

## 输出与范围

JSON 输出至 stdout，不写入输入、源码、日志或报告文件。调用者可将 stdout 重定向到
任务生成物目录。退出码 `0` 表示所有请求的输入核验吻合，`1` 表示哈希或名单不吻合，
`2` 表示输入无效、读取失败或路径不安全。参数错误由 argparse 返回 `2`。

`inputsVerified` 仅说明本次读取中已列出的输入吻合；`checkedFileCounts` 列明读取范围。
`testListComplete` 为 `true` / `false` 表示完整名单相等与否，未请求时为 `null`。
它不判断测试执行通过，也不验证未列文件、构建来源、清单签名或运行期间文件不变。
原 QA 证据继续定义编译、真实 CAS、Runtime、Native GUI、Chrome、冷开及视觉验收范围；
工具不能提升这些结论。源冻结和唯一 QA 构建/运行调度继续遵循原阶段规则。

## 工具回归

```bash
PYTHONDONTWRITEBYTECODE=1 \
CELL_ACCEPTANCE_TEST_TMP=/Volumes/App/codex/task/tmp/candidate-verifier \
python3 scripts/test_verify_acceptance_candidate.py -v
```

测试仅使用 Python 标准库，fixture 放在上述专用目录，完成后清理。未显式配置时使用
`/Volumes/App/codex/acceptance-candidate-verifier/tmp`。覆盖有效输入、错误源码/工具/锁文件、
错误二进制、路径与软链接逃逸、类型/版本/SHA 拒绝、空名单、精确名称/数量和只读性质。
这些是核验工具自身的回归，不替代产品测试。
