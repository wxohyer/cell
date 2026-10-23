# 字体后续重点收尾实施记录

2026-10-23，用户批准[实施计划](font-memory-followups-closeout-plan.md)的 C1 → C2 → C3 → C4 及明确列出的旧代码清理。
基线 main `52b35d0c42bd0e2e3525482c69ef9641f7930465`，集成分支 `codex/font-followups-closeout`。
编码代理使用 GPT-6.1 Sol / High；独立测试与实际运行代理使用 GPT-6.1 Sol / Low。
四阶段实现位于独立工作区，完成后按阶段整合、验证、同步文档并提交。

## 当前状态

| 阶段 | 实现 | 测试与实际运行 | 提交 |
| --- | --- | --- | --- |
| C1 Button 最终样式一次应用 | 已完成 | 自动回归、Native 两态视觉、Web 主题运行；限制见下 | `1be3ac7c` |
| C2 Plot 合同回归 | 已完成 | 22 独立测试通过；正式 Native Player VM 实际参数更新 | 本节随 C2 提交 |
| C3 Inspector 有界观察 | 隔离候选已验证，待整合 | bounded 25/25、Scene 66/66；实际运行待做 | 待提交 |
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

## C2：Plot 合同回归

生产采样、预算和调度没有变更。两项旧空点预期改为按系列精确比较旧分段与点序；
双参数 a·b·x 夹具验证半写 tuple 不被接受，完整参数只推进一次 revision，最终结果保留原数学精度。
各系列可在不同安全点完成，不增加跨系列同帧发布屏障；新增非有限结果、空定义域清图及 Stop 身份退休回归。

显式 features=hosts、正式签名 helper/pin 与独立 Helpers 布局下，22 个独立测试、24 次执行通过：
两原 exact 各 1、Plot Host 8、driver 4、暂停输入 1、输入帧 7、Run 生命周期 1、领域准备失败回滚 1。
零匹配的 plot_sampling 筛选被拒绝计为通过，原日志保留，配方改用实际列出的 driver 测试。

本次新构建正式 Cell Player 包，搭配不可变已发布课件（SHA 11e0eac34ec1e27329bb22fb3f224c3025cb2f568e04a7df5bb7f80f7f0d34db）。
功能包使用普通 Release：LTO=false、codegen-units=16、strip=debuginfo、debug=0；
没有发行或性能结论。测试 helper 与运行包 helper 哈希分列，未混用 pin。
实际 Native 激活窗口后进入函数画廊，聚焦数值框把 a=1 改为 2，b=1/c=0 保持；
主代理查看前后截图，正弦振幅、指数曲线更新，五曲线与定义域/间断缺口可见。
键盘批次工具超时后只读恢复与同 PID CG 截图确认了后态，未重放输入；窗口未激活时的无效果动作未计通过。
标准 Quit 成功且 PID2033 退出。逐帧 Sampling 连续性由完整点序回归验证，截图只证明实际终态；
本阶段未新跑 Web Player VM。初始二次式在当前视口有裁剪现象，按测试收尾范围记录，未扩大为课件视觉修复。
文档、fmt、diff 检查通过。来源、精确命令、产物和限制见[C2 回执](evidence/font-memory-closeout-2026-10-23/c2.json)。
