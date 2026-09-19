# 属性纠正的测量证据

## 新匹配诊断

`matched-before` / `matched-after` 是 038bfcc2 → 879676e3；`matched-after-repeat` /
`matched-before-repeat` 反向复测。每份 execution.json 记录源提交/探针/二进制摘要、进程退出码，
summary.json 严格排除 detailed。所有原始 stdout/stderr 与构建日志一并保存。
机器、顺序、主机环境检查与源码身份的区别见[完整结果](../../property-font-correction-results-2026-09-19.md)。

## 旧测量

来源：审查时保留的 `/private/tmp/cell-audit-before`（`b451a483`）和
`/private/tmp/cell-audit-after`（`49ee1ca6`）。日志原样复制，没有重新运行旧二进制。

`legacy-before` / `legacy-after` 的 summary 由 `scripts/three_editor_audit.py summarize`
生成，记录原文件 SHA256、12 个正常样本和排除的详细样本数。两边均有 17 个操作组和 10 个
Undo/Redo/保存重开 CHECK。缺原始退出码及同期完整环境/系统负载记录，完成证据标作 legacy_inferred。

after 重复注入过部分探针；两边非对称，校正统计不能让旧测量变成严格性能验收。
数字只用于定位热点，禁止把 detailed 的计数、inclusive 时间或小幅百分比作为正式提速证据。

新测量统一通过 `scripts/three_editor_audit.py prepare <detached-worktree>` 一次生成，记录
源提交、生成器及输出 SHA256。再次运行相同状态只验证不改写；中断、源或产物变化必须重新建立
隔离 worktree。构建与测量分开、逐个复制同名 example 二进制后串行运行。
