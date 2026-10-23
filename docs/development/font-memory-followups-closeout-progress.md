# 字体后续重点收尾实施记录

2026-10-23，用户批准[实施计划](font-memory-followups-closeout-plan.md)的 C1 → C2 → C3 → C4 及明确列出的旧代码清理。
基线 main `52b35d0c42bd0e2e3525482c69ef9641f7930465`，集成分支 `codex/font-followups-closeout`。
编码代理使用 GPT-6.1 Sol / High；独立测试与实际运行代理使用 GPT-6.1 Sol / Low。
四阶段实现位于独立工作区，完成后按阶段整合、验证、同步文档并提交。

## 当前状态

| 阶段 | 实现 | 测试与实际运行 | 提交 |
| --- | --- | --- | --- |
| C1 Button 最终样式一次应用 | 已完成 | 自动回归、Native 两态视觉、Web 主题运行；限制见下 | 本节随 C1 提交 |
| C2 Plot 合同回归 | 隔离候选已冻结，待整合 | 待独立验证 | 待提交 |
| C3 Inspector 有界观察 | 隔离候选验证中 | 正在修正新增测试的 fixture/oracle | 待提交 |
| C4 流式报告与旧接口清理 | 隔离候选已冻结，待整合 | 隔离测试及报告对比通过；最终集成采样待做 | 待提交 |

原始生成物统一在 `/Volumes/App/codex/cell-font-followups-review-2026-10-23/implementation/`。
旧字体性能、生命周期与平台验收证据保留原来源，不自动换绑新源码或新二进制。

## C1：最终样式一次应用

声明式 prepare 直接组合主题、preset、作者覆盖及运行时所有权，内部一次提交最终 style 和 size 元数据。
删除临时 Button 和 commit 阶段的 preset 重放；保留既有真实 Layout 标记及公开 set_size 重复应用含义。
新增矩阵覆盖默认/三档、显式字号与几何、重复主题、样式所有权和预先失效。

独立 Sol 6.1 Low 验证：定向 21/21；完整 EUI 1060 通过、0 失败、9 忽略；Showcase 56 通过、1 忽略。
Native Release、四包 wasm check 和实际 Trunk Web 构建通过。主代理复核冻结源码及四张两态截图。
Native 实际观察 Button 深浅两态与文字/几何；标准 bundle Quit 成功且 PID 退出。
CUA 主题调用及部分只读回读超时，后态 CG 截图证明部分动作已生效，但导航/视口变动归因不明，
Native 焦点稳定与完整切换操作链仍不计通过。未因工具问题修改产品或放宽输入门。
Web 在 1710×952、DPR2 的实际 Canvas 上完成 Dark→Light→Dark→Light，按钮文字和几何稳定；
可见 c 跨主题保留，重新聚焦后单次 z 得到 cz。多字符工具请求只观察到首字符，不扩称完整输入验收；
浏览器告警/错误记录为空，自有服务、标签及 Native 进程均已关闭。

保留首轮旧 rlib 误复用日志（导入保留了早于基线构建的 mtime），清理缓存并正确刷新源 mtime 后原失败通过。
随后新增矩阵对完全无样式 Button 的默认 padding 预期不符，按现有主题管理合同纠正并补初始几何断言，
未削弱 Paint/Layout、所有权与预先失效检查。后续导入统一不保留旧 mtime。
文档、fmt、diff 检查通过。完整原始来源、SHA、工具错误和运行限制见[C1 回执](evidence/font-memory-closeout-2026-10-23/c1.json)。
