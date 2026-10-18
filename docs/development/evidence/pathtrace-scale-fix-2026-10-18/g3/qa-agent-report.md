# 独立 QA 记录

- 日期：2026-10-18
- 执行角色：独立测试代理，GPT-6.1 Sol，轻度推理。
- 源码目录：`/Volumes/App/worktrees/da29/Cell`
- 分支：`codex/pathtrace-audit-fixes`
- 观察 HEAD：`e2f3793be64fd53ce673a69e89576afe2232bb36`，加当前 G3 工作树改动。
- 结论：本次指定范围通过，无需修复；已转发三名实现负责人及主代理。

## 普通 CPU 测试

执行命令：

```sh
python3 /Volumes/App/codex/Cell-pathtrace-scale-fix-2026-10-18/run.py qa-agent-cpu -- cargo test --locked --offline -p render --features pathtrace --test pathtrace_scaled_intersection --test pathtrace_scaled_emission -- --test-threads=1 --nocapture
```

退出码 0。`pathtrace_scaled_intersection` 为 1 passed / 0 failed / 1 ignored；`pathtrace_scaled_emission` 为 1 passed / 0 failed / 4 ignored。合计 2 passed / 0 failed / 5 ignored。5 个 ignored 实际 GPU 用例未执行，不计为 GPU 通过。

- 原始日志：`/Volumes/App/codex/Cell-pathtrace-scale-fix-2026-10-18/qa-agent-cpu.log`
- 日志 SHA-256：`a1e7fe8341280e009fecdcff6460bac1e172166799f6a138ffdd03c4fa58dbd2`

## 实际 Native UI

通过 `cua_repl` 绑定 `dev.cell.pathtrace.scale.fix`。应用为 `/Volumes/App/codex/Cell-pathtrace-scale-fix-2026-10-18/native/Cell Pathtrace Scale Fix.app`，当前独立验收项目在 UI 中显示 `NativeAudit`，配方为 `New Render Recipe.cellrenderrecipe`。

实际点击“光栅”后 AX 确认“光栅 · 当前”；随后实际点击“光追”，观察到渐进采样 5/16，随后 AX 与截图均确认“采样完成 · 16/16 SPP”，降噪 Off。完成图中绿色面清晰可见。没有修改作者参数。

- 截图：[qa-agent-native.png](qa-agent-native.png)
- AX 完成状态：[qa-agent-native-ax.txt](qa-agent-native-ax.txt)

范围限制：本代理仅运行以上普通测试与指定 Native 切换、完成状态和视觉确认；未执行 ignored GPU 专项、Web、额外保存重开或其它矩阵。没有修改生产文件或提交代码。
