# 三维与课件特效实施记录

日期：2026-09-08。分支：`codex/three-d-foundation`，起点：`1c6ef68`。
用户已批准[实施步骤](three-d-implementation-plan.md)；决策见
[ADR-0027](../adr/0027-three-d-domain-and-effects.md)。

## 状态

| 批次 | 状态 | 证据 |
| --- | --- | --- |
| D0a 退役旧实验 | 进行中 | 已确认正式UI与实验消费边界，环境检查通过 |
| D0b 三维文档内核 | 未开始 | 按计划直接更新正式调用方，无兼容层 |
| D1–D9 / F0–F5 | 未开始 | 阶段/依赖以实施计划为准，不预填通过 |

## 开工检查

- 起点仅含本任务上一轮设计文档修改；无其他源码修改，均保留并纳入批准方案。
- `python3 scripts/check_environment.py`：通过；Rust/Cargo 1.90.0，native/wasm目标存在，
  locked metadata成功；全部受跟踪LFS大小/摘要检查通过，含`simsun.ttf`。
- GPU/浏览器尚未在本轮运行；环境脚本不证明GUI可用。
